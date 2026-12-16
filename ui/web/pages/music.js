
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
  let timer = null;
  let nextAt = 0;
  let step = 0;
  const playing = new Set();
  const controls = [...document.querySelectorAll("[data-game-music]")];

  function renderButtons() {
    for (const button of controls) {
      button.setAttribute("aria-pressed", String(!muted));
      button.textContent = muted ? "音樂關閉" : "音樂開啟";
    }
  }

  function playNote(midi, start, duration, peak, type) {
    const voice = context.createOscillator();
    const envelope = context.createGain();
    voice.type = type;
    voice.frequency.value = 440 * 2 ** ((midi - 69) / 12);
    envelope.gain.setValueAtTime(0.0001, start);
    envelope.gain.exponentialRampToValueAtTime(peak, start + 0.018);
    envelope.gain.exponentialRampToValueAtTime(0.0001, start + duration);
    voice.connect(envelope);
    envelope.connect(output);
    playing.add(voice);
    voice.addEventListener("ended", () => {
      playing.delete(voice);
      voice.disconnect();
      envelope.disconnect();
    }, { once: true });
    voice.start(start);
    voice.stop(start + duration + 0.005);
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

  function sync() {
    const play = !muted && !document.hidden && context?.state === "running" &&
      (app.state.page === "rhythm" ? rhythmPlaying : active && ["game", "pro"].includes(app.state.page));
    if (!play) {
      if (timer === null) return;
      clearInterval(timer);
      timer = null;
      for (const voice of playing) voice.stop();
      return;
    }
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
      output.gain.value = 0.17;
      output.connect(context.destination);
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
  return (playingRhythm) => {
    rhythmPlaying = playingRhythm;
    sync();
  };
}
