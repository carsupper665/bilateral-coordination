// 星跳小隊的共用 SVG 圖稿。兩個遊戲共用一份漸層、字形與圖示。
export const definitions = `<svg width="0" height="0" aria-hidden="true" class="stage-defs" style="position:absolute"><defs>
<linearGradient id="night" x2="0" y2="1"><stop stop-color="#181442"/><stop offset=".33" stop-color="#39348c"/><stop offset=".61" stop-color="#7a63d7"/><stop offset=".82" stop-color="#e79fe4"/><stop offset="1" stop-color="#ffb695"/></linearGradient>
<linearGradient id="globe" x1=".2" x2=".75" y2="1"><stop stop-color="#ffda9b"/><stop offset=".28" stop-color="#ff9daa"/><stop offset=".65" stop-color="#d26ad5"/><stop offset="1" stop-color="#7748bb"/></linearGradient>
<linearGradient id="cloud" x2="0" y2="1"><stop stop-color="#e9adfb"/><stop offset=".42" stop-color="#a77de1"/><stop offset="1" stop-color="#7259c0"/></linearGradient>
<linearGradient id="laneBG" x2="0" y2="1"><stop stop-color="#18194f" stop-opacity=".75"/><stop offset="1" stop-color="#272161" stop-opacity=".97"/></linearGradient>
<linearGradient id="plum" x2="0" y2="1"><stop stop-color="#fbebff"/><stop offset="1" stop-color="#c08aff"/></linearGradient>
<linearGradient id="peach" x2="0" y2="1"><stop stop-color="#fff4a2"/><stop offset=".45" stop-color="#ffca6e"/><stop offset="1" stop-color="#ff7978"/></linearGradient>
<linearGradient id="gold" x2=".12" y2="1"><stop stop-color="#fffab5"/><stop offset=".44" stop-color="#ffdf57"/><stop offset="1" stop-color="#ffa02f"/></linearGradient>
<linearGradient id="mint" x1=".2" x2=".5" y2="1"><stop stop-color="#c0ffae"/><stop offset=".55" stop-color="#74edaa"/><stop offset="1" stop-color="#38c3a1"/></linearGradient>
<linearGradient id="suit" x2=".1" y2="1"><stop stop-color="#c5a1ff"/><stop offset="1" stop-color="#8650d7"/></linearGradient>
<radialGradient id="ball" cx=".35" cy=".25" r=".78"><stop stop-color="#fff"/><stop offset=".3" stop-color="#fff9a2"/><stop offset=".73" stop-color="#ffce46"/><stop offset="1" stop-color="#ff8446"/></radialGradient>
<radialGradient id="aura"><stop stop-color="#fffbaa" stop-opacity=".88"/><stop offset=".33" stop-color="#ffca54" stop-opacity=".58"/><stop offset="1" stop-color="#ffb04e" stop-opacity="0"/></radialGradient>
<path id="spark" d="M0-12 Q1-2 10 0 Q1 1 0 12 Q-1 1-10 0 Q-1-2 0-12" fill="currentColor"/>
<path id="star" d="M-8-33 Q0-47 8-33 L17-18 35-15 Q51-12 39 1 L26 14 29 32 Q30 46 16 39 L0 31 -16 39 Q-30 46-29 32 L-26 14 -39 1 Q-51-12-35-15 L-17-18Z"/>
<g id="buddy" stroke-linecap="round" stroke-linejoin="round">
<use href="#star" y="3" stroke="#271942" stroke-width="9" fill="#bf5b41"/>
<use href="#star" stroke="#fff0ac" stroke-width="3.5" fill="url(#gold)"/>
<path d="M-30-9L-20-11M-9-19L-3-30" stroke="#fffde1" stroke-width="5"/>
<g fill="#47244d"><ellipse cx="-12" cy="3" rx="3.8" ry="6.5"/><ellipse cx="12" cy="3" rx="3.8" ry="6.5"/></g>
<g fill="#ff8060"><ellipse cx="-21" cy="11" rx="6" ry="3.8"/><ellipse cx="21" cy="11" rx="6" ry="3.8"/></g>
<path d="M-5 12Q0 19 5 12" stroke="#4f2747" fill="none" stroke-width="3.7"/>
</g>
<symbol id="mascot" viewBox="-56 -53 112 110"><use href="#buddy"/></symbol>
<symbol id="logo" viewBox="-69 -58 137 116">
<path d="M-18 2L-63-18Q-56 8-29 15L-55 15Q-48 29-21 28" fill="#7bf4f4" stroke="#423593" stroke-width="4" stroke-linejoin="round"/>
<use href="#buddy" transform="translate(12 -3) rotate(10)"/>
<use href="#spark" color="#fff6b1" x="-37" y="-32"/><use href="#spark" transform="translate(58 23) scale(.68)" color="#fff"/>
</symbol>
<symbol id="hand" viewBox="0 0 38 53"><path d="M4 27H26V39Q26 52 15 52Q4 52 4 39Z"/><rect x="4" y="15" width="4.7" height="20" rx="2.35"/><rect x="9.8" y="7" width="4.8" height="26" rx="2.4"/><rect x="15.7" y="3" width="4.8" height="30" rx="2.4"/><rect x="21.4" y="8" width="4.7" height="26" rx="2.35"/><path d="M22 47Q32 43 36.4 30Q37 26.6 34.2 26Q32 25.8 31 28.4Q29 33.5 24 36Z"/></symbol>
<symbol id="shield" viewBox="0 0 24 24"><path d="M12 2 21 5V11Q21 18 12 22Q3 18 3 11V5Z" fill="none"/><path d="m12 7 1.6 3.1 3.4.6-2.5 2.4.5 3.4-3-1.6-3 1.6.5-3.4L7 10.7l3.4-.6Z" stroke="none"/></symbol>
<symbol id="music" viewBox="0 0 24 24"><path d="M9 17V6L21 3V15M9 9 21 6" fill="none"/><ellipse cx="5.8" cy="17.6" rx="3.3" ry="2.8"/><ellipse cx="17.8" cy="15" rx="3.3" ry="2.8"/></symbol>
<symbol id="sound" viewBox="0 0 24 24"><path d="M3 9H7L12 5V19L7 15H3Z"/><path d="M16 8Q20 12 16 16M19 4Q26 12 19 20" fill="none"/></symbol>
<symbol id="mute" viewBox="0 0 24 24"><path d="M3 9H7L12 5V19L7 15H3Z"/><path d="M16 9 22 15M16 15 22 9"/></symbol>

 <clipPath id="planet"><circle r="78"/></clipPath>
 <linearGradient id="meteor"><stop stop-color="#9b98ff" stop-opacity="0"/><stop offset="1" stop-color="#fff"/></linearGradient>

<g id="combo-letters" stroke-linejoin="round">${letters()}</g>
 <g id="wing" stroke-linejoin="round" stroke="#281955" stroke-width="5">
 <path d="M2 10Q-27 3-47-9Q-43 10-27 15L-37 17Q-31 29-18 31L-23 35Q-13 45 5 42Z" fill="#ffbc46"/>
 <path d="M1 8Q-24 4-45-8Q-40 8-11 13L-34 16Q-23 26-10 25L-18 32Q-11 38 2 37Z" stroke="none" fill="#fff7c9"/>
 </g>
</defs></svg>`;

const rep = (n, fn) => Array.from({ length: n }, (_, i) => fn(i)).join("");
export const at = (x, y, s = 1, a = 0) => `translate(${x} ${y}) rotate(${a}) scale(${s})`;
let seed = 7908;
const rand = () => (seed = seed * 16807 % 2147483647) / 2147483647;

// Layered night sky, painted with paths so it scales without external assets.
export function sky() {
 const pine=(x,y,s,c)=>`<path fill="${c}" transform="${at(x,y,s)}" d="M-4 4V-25L-32-24Q-21-38-16-50L-25-48Q-13-64-11-74L-17-71Q-6-90 0-111Q6-90 17-71L11-74Q13-64 25-48L16-50Q21-38 32-24L4-25V4"/>`;
 const stars=rep(208,i=>{
 let x=rand()*1440,y=rand()*614,s=.18+rand()*.79;
 return `<g transform="${at(x,y,s)}" opacity="${.43+rand()*.56}"><g class="twinkle" style="animation-delay:-${rand()*4}s;animation-duration:${1+rand()*3}s">${i%6?'<circle r="'+(1+rand()*2.4)+'" fill="#e4e1ff"/>':'<use href="#spark" color="'+(i%4?'#fff5ad':'#adf6ff')+'"/>'}</g></g>`
 });
 const cloudbank=(y,c,offset,h)=>`<path fill="${c}" d="M-80 835 L-80 ${y} ${rep(22,i=>'q38 '+(-20-rand()*h)+' 76 '+(i<10?rand()*13:-rand()*13))} V835Z" transform="translate(${offset} 0)"/>`;
 const hills=rep(2,i=>`<g transform="translate(${i?1440:0} 0) scale(${i?-1:1} 1)">
 <path d="M-10 502 Q44 456 86 509 Q148 496 162 563 Q216 537 241 598 Q287 560 356 650 Q366 706 455 742 Q507 784 551 823 H-10Z" fill="url(#cloud)"/>
 <path d="M-10 502 Q44 456 86 509 Q148 496 162 563 Q216 537 241 598 Q287 560 356 650" fill="none" stroke="#ffcef7" stroke-width="5"/>
 <path d="M-10 530Q62 491 74 540Q147 530 147 580Q213 562 257 636L342 820H-10" fill="#ae85e5"/>
 <path d="M-15 580Q36 591 39 630Q104 592 140 641Q210 629 211 696L307 810H-15" fill="#7659c1"/>
 ${rep(16,j=>pine(j*20,647+j*9,.4+rand()*.77,'#5f4cab'))}
 <path d="M-10 610Q154 667 308 778L600 844 H-10" fill="#53429e"/>
 ${rep(14,j=>pine(j*23,710+j*7,.56+rand()*1.04,'#393279'))}
 <path d="M-10 670Q144 693 383 810L-10 830" fill="#393279"/>
 ${pine(29,737,1.5,'#272363')}${pine(82,758,1.15,'#272363')}${pine(183,800,.86,'#272363')}
 <path d="M-10 698Q49 663 97 731Q146 700 197 766Q257 734 320 785Q380 773 476 828H-10" fill="#272363"/>
 <path d="M-5 766Q77 712 126 790Q178 760 222 803Q295 784 328 824H-5" fill="#1b184e"/>
 ${rep(21,j=>`<g transform="${at(rand()*215,622+rand()*183,.2+rand()*.68)}"><circle r="12" fill="url(#aura)" opacity=".5"/><circle r="3.2" fill="#ffef9a" class="twinkle" style="animation-delay:-${rand()*3}s"/></g>`)}
 </g>`);
 return `<rect width="1440" height="810" fill="url(#night)"/>
 <path d="M-70 405Q832 314 1315 -52L1530-4Q933 429-70 482Z" fill="#afa7ff" opacity=".048"/>
 <path d="M-70 421Q748 320 1264 -18" fill="none" stroke="#8979ed" opacity=".08" stroke-width="16"/>
 ${stars}
 ${[[315,137,1],[1089,249,.66],[1328,141,1.15],[77,384,.65]].map(([x,y,s])=>`<g transform="${at(x,y,-s,-26)}"><path d="M-116 0L0 -2L0 2Z" fill="url(#meteor)"/><use href="#spark" color="#fffce2" transform="scale(.65)"/></g>`).join('')}
 <g transform="translate(138 267) rotate(-22)"><g class="drift">
 <circle r="87" fill="#fc99e6" opacity=".07"/><ellipse rx="139" ry="28" fill="none" stroke="#b18aff" stroke-width="13"/>
 <circle r="78" fill="url(#globe)"/>
 <g clip-path="url(#planet)"><path d="M-89-55Q-11-12 89-41L90-23Q-4 1-84-34" fill="#ffddad" opacity=".36"/>
 <path d="M-88-22Q-27 8 92-13" stroke="#ffbeb4" fill="none" stroke-width="6" opacity=".48"/>
 <path d="M-94 2Q-27 41 83 8L87 38Q-43 66-98 28Z" fill="#e380cd"/>
 <path d="M-83 32Q-20 65 76 38" stroke="#ef99d3" fill="none" stroke-width="5"/>
 <path d="M-79-11A80 80 0 0 0 80 6Q32 107-79-11" fill="#5237aa" opacity=".34"/>
 <ellipse cx="-28" cy="-55" rx="23" ry="6" fill="#fff5c9" opacity=".42" transform="rotate(-10 -28 -55)"/></g>
 <path d="M-139 0A139 28 0 0 0 139 0" fill="none" stroke="#ffd6a9" stroke-width="12"/>
 <path d="M-139 0A139 28 0 0 0 139 0" fill="none" stroke="#fff5e1" stroke-width="3"/>
 <path d="M-155 -3A155 39 0 0 0 155 0" fill="none" stroke="#cca3fe" stroke-width="2" opacity=".7"/>
 </g></g>
 <g transform="translate(1290 365)"><g class="drift" style="animation-delay:-3s">
 <path d="M-119 0L-68 59L-48 45L-6 97L19 59L39 69L104 0" fill="#493689"/>
 <path d="M-117 1L-66 55L-81 12L-50 44L-56 4L-12 88L-20 0L13 57L43 11L39 64L101 1" fill="#624bb2"/>
 ${pine(-72,0,.68,'#282672')}${pine(-45,0,.94,'#3c318f')}${pine(71,3,.88,'#3b2c8e')}${pine(87,5,.52,'#282672')}
 <ellipse cx="-7" cy="0" rx="112" ry="19" fill="#51439a"/><ellipse cx="-7" cy="-6" rx="111" ry="15" fill="#9585ed"/>
 <g transform="translate(6 -13)" stroke="#35276f" stroke-width="4" stroke-linejoin="round">
 <path d="M-46 0L-41-53H41L46 0Q0 14-46 0" fill="#ccbcff"/><path d="M-17 5V-22A17 17 0 0 1 17-22V5" fill="#483378"/>
 <path d="M-10 6V-20A10 10 0 0 1 10-20V6" fill="#ffce76" stroke="none"/>
 <path d="M-44-50A44 44 0 0 1 44-50Z" fill="#816fea"/><path d="M-45-53A44 44 0 0 1 -1-94Q-26-81-24-51" fill="#a8a7fe" stroke="none"/>
 <path d="M-50-50H50V-40H-50Z" fill="#6550be"/>
 <g transform="translate(3 -77) rotate(-43)"><rect x="-9" y="-10" width="63" height="20" rx="5" fill="#ffb469"/><rect x="16" y="-14" width="40" height="28" rx="5" fill="#d5ccff"/><rect x="49" y="-18" width="13" height="36" rx="4" fill="#8065d7"/></g>
 <circle cx="-32" cy="-18" r="6" fill="#ffef9f"/><circle cx="32" cy="-18" r="6" fill="#ffef9f"/></g>
 <path d="M-101 43L-79 53L-85 72ZM44 102L64 83L73 88L54 115Z" fill="#544097"/>
 </g></g>
 <use href="#spark" x="1372" y="193" color="#ffe69b" class="pulse"/><use href="#spark" x="1203" y="235" color="#fff"/>
 ${cloudbank(555,'url(#cloud)',0,60)}${cloudbank(633,'#7360c7',-30,62)}${cloudbank(707,'#50459f',0,60)}
 <path fill="#302977" d="M0 700Q700 825 1440 680V810H0"/>${hills}`;
}
function letters(){
 // Custom italic arcade lettering, using solid paths with counters.
 const paths=[
 'M32 4Q25 0 18 0Q0 0 0 21Q0 42 18 42Q26 42 32 38L29 28Q16 35 14 25V17Q16 8 29 14Z',
 'M19 0Q0 0 0 21Q0 42 19 42Q38 42 38 21Q38 0 19 0M19 11Q25 11 25 21Q25 31 19 31Q13 31 13 21Q13 11 19 11',
 'M0 41V1H15L22 17L29 1H44V41H31V20L25 34H19L13 20V41Z',
 'M0 1H21Q37 1 35 13Q35 18 29 20Q37 22 37 30Q37 41 22 41H0ZM13 10V17H18Q26 13 18 10ZM13 25V32H19Q28 28 19 25Z'
 ];
 return [0,1,2,3,1].map((i,j)=>`<path fill-rule="evenodd" transform="translate(${[0,35,76,124,164][j]} 0)" d="${paths[i]}"/>`).join('');
}
export function comboArt() {
 return `

 <g class="wing"><use href="#wing" transform="translate(53 53) rotate(5)"/><use href="#wing" transform="translate(311 46) scale(-1 1) rotate(5)"/></g>
 <g data-part="comboText">
 <g transform="translate(54 9) rotate(-4 128 48) skewX(-9)">
 <g transform="translate(85 25) scale(.89 .97)">
 <use href="#combo-letters" y="6" stroke="#29174d" stroke-width="13" fill="#341953"/>
 <use class="letterRim" href="#combo-letters" y="4" stroke="#ca6431" stroke-width="6" fill="#cf6935"/>
 <use class="letterFace" href="#combo-letters" stroke="#fff4b8" stroke-width="4" fill="url(#gold)" paint-order="stroke fill"/>
 </g>
 <g text-anchor="middle" font-weight="1000" font-family="Arial Black, Segoe UI, sans-serif" font-size="84" stroke-linejoin="round" paint-order="stroke fill">
 <text class="count" x="45" y="68" stroke="#29174d" fill="#fffdf0" stroke-width="11">0</text>
 </g></g>
 <use href="#spark" color="#ffed9a" x="130" y="21"/><use href="#spark" color="#fff9bd" transform="translate(281 12) scale(.62)"/>
 </g>
 ${rep(3,i=>`<g transform="${at(181+(i-1)*46,i===1?110:105,.395,(i-1)*9)}">
 <use href="#star" fill="#28215e" stroke="#988bd7" stroke-width="6"/><use class="lit" data-part="lit${i}" href="#star" fill="url(#gold)" stroke="#fff4a4" stroke-width="6" opacity="0"/></g>`)}
 `;
}
function zombie(i){
 return `<g class="character"><g transform="scale(${i?-1:1} 1)" stroke="#29204c" stroke-width="4.3" stroke-linejoin="round" stroke-linecap="round">
 <g transform="translate(0 2)">
 <path d="M-22 36Q-35 50-33 60Q-25 66-13 60L-8 42M12 37L15 61Q32 67 35 57L27 37" fill="url(#mint)"/>
 <path d="M-28 15Q-35 37-37 51L-23 49L-17 55L-9 49L7 55L14 50L26 56L35 48L29 16" fill="url(#suit)"/>
 <path d="M0 26L-5 35L0 48L7 37L4 26" stroke-width="2.5" fill="#ffae57"/>
 <path d="M-26 20Q-43 17-51 35L-31 42L-23 35M25 20Q42 15 51 36L32 42L24 33" fill="#9d6ae6"/>
 <path d="M-37 28Q-40 16-50 17Q-58 17-55 25Q-65 20-65 31Q-65 43-54 44L-41 43Q-33 42-37 28ZM36 30Q39 16 49 16Q56 15 55 23Q65 19 65 30Q65 41 56 42L44 42Q33 42 36 30Z" fill="url(#mint)"/>
 <path d="M-55 26L-54 31M55 24L54 29" stroke-width="3"/>
 </g>
 <g transform="rotate(-5)">
 <path d="M-14-51Q-26-79-6-75L3-65Q6-89 30-83Q32-65 9-60L7-46" fill="#73e09c"/>
 <path d="M5-61L17-74" stroke="#259979" stroke-width="3"/>
 <path d="M-49-13Q-63-19-62-6Q-61 6-48 5M49-11Q60-18 61-5Q61 6 49 5" fill="#60d2a1"/>
 <path d="M-53-15Q-55-50-26-57Q-3-64 24-57Q52-53 52-18L52-4Q50 24 19 26L-18 26Q-54 25-53-6Z" fill="url(#mint)"/>
 <path d="M-45-27Q-43-45-27-48L-17-50" fill="none" stroke="#d9ffbd" stroke-width="6"/>
 <path d="M20-51Q19-43 24-40L41-36M28-45L25-35M36-42L33-33" stroke-width="3.4" fill="none"/>
 <g fill="#31af94" stroke="none"><circle cx="-12" cy="-38" r="4.5"/><circle cx="-3" cy="-44" r="2.7"/><circle cx="-42" cy="0" r="3.7"/></g>
 <g class="eye">
 <ellipse cx="-24" cy="-11" rx="13" ry="15" fill="#fffce7" stroke-width="3.5"/>
 <ellipse cx="24" cy="-9" rx="11.5" ry="13" fill="#fffce7" stroke-width="3.5"/>
 <g stroke="none" fill="#2a2147"><ellipse cx="-21.5" cy="-9" rx="8.3" ry="10.8"/><ellipse cx="22.5" cy="-7.5" rx="7" ry="9.5"/></g>
 <g stroke="none" fill="#fff"><circle cx="-24" cy="-13" r="3.3"/><circle cx="21" cy="-11" r="2.9"/></g>
 </g>
 <g stroke="none" fill="#fa9397"><ellipse cx="-33" cy="8" rx="7.7" ry="4.2"/><ellipse cx="32" cy="8" rx="7.7" ry="4.2"/></g>
 <path d="M-12 8Q-2 5 12 8Q12 21 1 21Q-10 21-12 8" fill="#50244e" stroke-width="3"/>
 <path d="M-8 8L-7 14H-1L0 8" stroke-width="1.7" fill="#fff"/>
 <path d="M-4 18Q2 13 7 18Q2 22-4 18" stroke="none" fill="#ff978e"/>
 </g></g></g>`;
}
export const laneX = (i,y)=>720+(i?1:-1)*(197+(y-243)*.166);
export function lane(i, rhythm) {
 const flip=i?'translate(1440 0) scale(-1 1)':'';
 const steps=rep(7,j=>{
   const y = 318.5 + 35 * j, left = 337 - 111 * (y - 243) / 361;
   return `<path d="M${left+10} ${y}H699" stroke="#b6c4ff" opacity=".18" stroke-width="2"/><path d="M${left+9} ${y}h17M681 ${y}h17" stroke="var(--light)" stroke-linecap="round" stroke-width="4" opacity=".54"/>`
 });
 return `<g id="${rhythm ? "rhythm" : "game-lane"}-${i ? "right" : "left"}" class="track ${i?'right':''}">
 <g transform="${flip}">
 <path d="M358 241H679Q704 241 704 266V611H231L331 264Q337 241 358 241Z" fill="url(#laneBG)" stroke="#271b5d" stroke-width="13"/>
 <path class="wash" d="M358 241H679Q704 241 704 266V611H231L331 264Q337 241 358 241Z"/>
 <path d="M231 611L331 264Q337 241 358 241H679Q704 241 704 266V611" stroke="var(--light)" stroke-width="4" fill="none"/>
 <path d="M244 605L344 266M694 266V604" fill="none" stroke="var(--haze)" stroke-width="4" opacity=".28"/>
 ${steps}
 <g opacity=".4" fill="var(--light)">${rep(24,j=>`<circle cx="${366+rand()*300}" cy="${260+rand()*320}" r="${rand()*1.9+.4}"/>`)}</g>
 <g transform="translate(522 258)">
 <ellipse rx="76" ry="19" fill="var(--haze)" opacity=".18"/>
 <ellipse rx="64" ry="13" fill="#1c164c" stroke="var(--light)" stroke-width="3.6"/>
 <ellipse rx="48" ry="7" stroke="var(--haze)" opacity=".62" fill="none" stroke-width="2"/>
 <path d="M-55 5Q3 18 55 5" stroke="white" fill="none" stroke-width="3"/>
 <use href="#spark" color="#fff" transform="translate(-57 -7) scale(.65)" class="pulse"/>
 </g>
 <g visibility="${rhythm ? "visible" : "hidden"}">
 <path d="M272 497H701V589H245Z" fill="#ffcf54" opacity=".24"/>
 <path d="M272 497H701" stroke="#fff2a0" stroke-width="4" stroke-dasharray="12 9"/>
 <path d="M245 589H701" stroke="#ffdc63" stroke-width="6"/>
 <path d="M278 543H669" stroke="#ffdb74" stroke-width="3" stroke-dasharray="5 11" stroke-linecap="round"/>
 <path d="M280 528L297 543L280 558M667 528L650 543L667 558" fill="none" stroke="#ffe688" stroke-width="8" stroke-linejoin="round" stroke-linecap="round"/>
 </g>
 </g>
 ${rhythm ? '<g data-part="notes'+i+'"></g>' : `<g data-part="mob${i}" style="display:none"><g><ellipse cy="61" rx="78" ry="15" fill="#130f39" opacity=".52"/>
 <ellipse cy="60" rx="72" ry="12" stroke="var(--light)" stroke-width="2.7" opacity=".72" fill="var(--haze)" fill-opacity=".26"/></g>
 <g data-part="guide${i}" class="pulse" stroke="#fff5a1" stroke-width="6" fill="none" stroke-linejoin="round" stroke-linecap="round"><path d="M-97-19L-84-5L-97 9M97-19L84-5L97 9"/></g>
 ${zombie(i)}
 <g data-part="distance${i}" transform="translate(${i ? 141 : -141} 0)">
 <circle r="29" fill="#21194c" stroke="#fff2a0" stroke-width="4"/>
 <text fill="#fff5be" font-size="39" font-weight="900" text-anchor="middle" y="13"></text>
 </g></g>`}
 <g data-part="ripple${i}" opacity="0"><ellipse rx="79" ry="23" stroke="#fff8b7" stroke-width="4" fill="none"/></g>
 <g data-part="bounce${i}" style="display:none"><g class="drift" style="animation-duration:1s">
 <circle r="44" fill="#754bab" stroke="#f3d5ff" stroke-width="5"/><path transform="scale(${i?1:-1} 1)" d="M-21-4H5Q25-4 24 12Q23 25 7 25H-3M-7-18L-22-4L-7 10" stroke="white" fill="none" stroke-width="8" stroke-linecap="round" stroke-linejoin="round"/>
 </g></g></g>`;
}
export const orb = `
 <g class="trail">${rep(5,j=>`<circle cy="${-50-j*19}" r="${22-j*4}" fill="#fff8ab" opacity="${.35-.06*j}"/>`)}</g>
 <circle r="91" fill="url(#aura)"/>
 <circle r="42" fill="url(#ball)" stroke="#fff6b6" stroke-width="4"/>
 <use href="#star" transform="scale(.62)" fill="#fffde0" stroke="#fff" stroke-width="2"/>
 <ellipse cx="-21" cy="-24" rx="9" ry="5" transform="rotate(-42 -21 -24)" fill="white"/>
 <circle data-halo r="54" stroke="#fffbd4" fill="none" stroke-width="4" stroke-dasharray="13 9" class="pulse"/>
 `;
export const shot = `<g data-part="shot" style="display:none"><circle r="62" fill="url(#aura)"/><circle r="22" fill="url(#ball)" stroke="#fff" stroke-width="3"/><use href="#star" transform="scale(.31)" fill="white"/></g>`;
