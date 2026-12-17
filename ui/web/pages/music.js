
const STEP_SECONDS = 0.25;
const MELODY = [
  76, null, 79, 81, null, 79, 74, null,
  72, 76, null, 79, 77, null, 74, null,
  76, null, 81, 84, null, 83, 79, null,
  74, null, 77, 76, 72, null, null, null,
];
const BASS = [48, 48, 45, 45, 53, 53, 55, 48];
const STORAGE_KEY = "bilateral.game_music";

export function initGameMusic(app) {
  let muted = localStorage.getItem(STORAGE_KEY) === "off";
  let active = false;
  let rhythmPlaying = false;
  let context = null;
  let output = null;
  let effects = null;
  let timer = null;
  let nextAt = 0;
  let step = 0;
  const playing = new Set();
  let restNotes = [];
  const controls = [...document.querySelectorAll("[data-game-music]")];

  function renderButtons() {
    for (const button of controls) {
      button.setAttribute("aria-pressed", String(!muted));
      button.innerHTML = `<svg class="ico" aria-hidden="true"><use href="#${muted ? "mute" : "sound"}"/></svg>${muted ? "聲音關閉" : "聲音開啟"}`;
      button.title = muted ? "開啟背景音樂與音效" : "關閉背景音樂與音效";
    }
  }

  function voice(f, end, start, duration, peak, type, attack, pan, bus) {
    const oscillator = context.createOscillator();
    const envelope = context.createGain();
    const panner = pan && context.createStereoPanner ? context.createStereoPanner() : null;
    oscillator.type = type;
    oscillator.frequency.setValueAtTime(f, start);
    oscillator.frequency.exponentialRampToValueAtTime(end, start + duration * .74);
    envelope.gain.setValueAtTime(.0001, start);
    envelope.gain.exponentialRampToValueAtTime(peak, start + attack);
    envelope.gain.exponentialRampToValueAtTime(.0001, start + duration);
    oscillator.connect(envelope);
    if (panner) {
      panner.pan.value = pan;
      envelope.connect(panner).connect(bus);
    } else envelope.connect(bus);
    playing.add(oscillator);
    oscillator.onended = () => {
      playing.delete(oscillator);
      oscillator.disconnect();
      envelope.disconnect();
      panner?.disconnect();
    };
    oscillator.start(start);
    oscillator.stop(start + duration + .005);
    return oscillator;
  }

  function playNote(midi, start, duration, peak, type) {
    const f = 440 * 2 ** ((midi - 69) / 12);
    voice(f, f, start, duration, peak, type, .018, 0, output);
  }

  function effect(f, end, delay, duration, peak, type, attack, pan = 0) {
    return voice(f, end, context.currentTime + .008 + delay, duration, peak, type, attack, pan, effects);
  }

  function bell(f, delay, volume, pan) {
    effect(f, f, delay, .79, volume, "sine", .006, pan);
    effect(f * 2.01, f * 2, delay, .32, volume * .27, "sine", .005, pan);
    effect(f * 3.02, f * 3, delay, .16, volume * .092, "sine", .004, pan);
    effect(f * .5, f * .5, delay, .42, volume * .37, "triangle", .013, pan);
  }

  function sound(event, side = 0, n = 0, delay = 0) {
    if (timer === null || document.hidden) return;
    const pan = side === 0 ? -.31 : .31;
    // 音效響起時輕壓背景旋律，接回與集星時保留鈴音尾韻。
    const now = context.currentTime;
    output.gain.cancelScheduledValues(now);
    output.gain.setTargetAtTime(.045, now, .014);
    output.gain.setTargetAtTime(.13, now + (event === "collect" ? .65 : .28), .16);
    switch (event) {
      case "step":
        effect(side ? 323 : 241, 115, 0, .135, .19, "sine", .008, pan);
        break;
      case "hit": {
        const scale = [392, 493.88, 587.33, 659.25, 783.99, 987.77, 783.99, 880, 1174.66];
        const f = scale[(n - 1) % scale.length];
        bell(f, delay, .31, pan);
        if (n >= 3) bell(f * .5, delay + .07, .23, -pan);
        if (n >= 6) bell(f * 1.5, delay + .12, .12, pan);
        if (n >= 9) bell(f * 2, delay + .2, .075, -pan);
        break;
      }
      case "oops":
        effect(405, 206, 0, .29, .24, "sine", .017, pan);
        effect(307, 245, .145, .26, .16, "triangle", .012, pan);
        break;
      case "back":
        bell(493.88, 0, .2, -pan);
        bell(587.33, .072, .21, pan);
        break;
      case "rest":
        restNotes = [
          effect(329.63, 329.63, 0, .46, .22, "triangle", .026),
          effect(261.63, 261.63, .17, .61, .21, "sine", .031),
        ];
        break;
      case "collect":
        [783.99, 987.77, 1174.66, 1567.98].forEach((f, i) =>
          bell(f, delay + .24 + i * .083, .135 - i * .015, (i - 1.5) * .25));
        break;
      case "beat": {
        const f = [196, 247, 294][n - 1];
        effect(f, f, 0, .32, .155, "sine", .014, pan);
        effect(2 * f, 2 * f, 0, .13, .066, "triangle", .006, pan);
        break;
      }
      case "ready":
        effect(587.33, 587.33, 0, .17, .12, "sine", .012, pan);
        effect(880, 880, .038, .14, .05, "sine", .008, pan);
        break;
      case "early":
        effect(210, 275, 0, .22, .13, "sine", .01, pan);
        break;
    }
  }

  function schedule() {
    if (nextAt < context.currentTime) nextAt = context.currentTime + 0.025;
    while (nextAt < context.currentTime + 0.15) {
      const pitch = MELODY[step];
      if (pitch !== null) playNote(pitch, nextAt, 0.21, 0.12, "triangle");
      if (step % 4 === 0) playNote(BASS[step / 4], nextAt, 0.37, 0.12, "sine");
      nextAt += STEP_SECONDS;
      step = (step + 1) % MELODY.length;
    }
  }

  function stop(keep = []) {
    clearInterval(timer);
    timer = null;
    for (const voice of playing) {
      if (!keep.includes(voice)) voice.stop();
    }
    restNotes = [];
  }

  function sync() {
    const play = !muted && !document.hidden && context?.state === "running" &&
      (app.state.page === "rhythm" ? rhythmPlaying : active && app.state.page === "game");
    if (!play) return stop();
    if (timer !== null) return;
    nextAt = context.currentTime + 0.025;
    schedule();
    timer = setInterval(schedule, 35);
  }

  function unlock() {
    if (muted || !window.AudioContext) return;
    if (!context) {
      context = new AudioContext();
      output = context.createGain();
      effects = context.createGain();
      output.gain.value = .13;
      effects.gain.value = .42;
      const limiter = context.createDynamicsCompressor();
      limiter.threshold.value = -13;
      limiter.ratio.value = 5;
      output.connect(limiter);
      effects.connect(limiter);
      limiter.connect(context.destination);
    }
    if (context.state === "running") sync();
    else context.resume().then(sync).catch(() => {});
  }

  const playButtons = "#dev-start-game, #res-play-again, #game-resume-btn, #game-anomaly-resume, #rhythm-start, #rhythm-resume";
  document.addEventListener("click", (event) => {
    if (event.target.closest(playButtons)) unlock();
  }, true);
  for (const button of controls) {
    button.addEventListener("click", () => {
      muted = !muted;
      try { localStorage.setItem(STORAGE_KEY, muted ? "off" : "on"); } catch {}
      renderButtons();
      if (muted) sync();
      else unlock();
    });
  }

  app.onCoreEvent((event) => {
    if (event.type !== "GameState") return;
    active = ["WaitCenter", "Prompt", "Feedback"].includes(event.phase);
    sync();
  });
  app.onPageChange(sync);
  document.addEventListener("visibilitychange", sync);
  renderButtons();
  return {
    sound,
    setRhythmPlaying(value, finalMiss = false) {
      rhythmPlaying = value;
      if (finalMiss && restNotes.length) {
        const last = restNotes.at(-1);
        stop(restNotes);
        return new Promise(resolve => last.addEventListener("ended", resolve, { once: true }));
      }
      sync();
    },
  };
}
