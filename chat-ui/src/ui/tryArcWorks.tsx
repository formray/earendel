import type { ReactNode } from "react";

// Two-color shadows and a shared set of inks keep the prints legible as thumbnails.
const ink = "#122943", blue = "#295885", teal = "#11797D", jade = "#54C4B0";
const paper = "#FFF0C8", sand = "#EBB969", gold = "#FFCC57", red = "#F15D43";
const plum = "#523E78", lilac = "#A591D5", rust = "#A23837";

const ground = (fill: string) => <rect width="240" height="120" fill={fill} />;
const stars = (
  <path fill={paper} d="M22 18l1 5 5 1-5 1-1 5-1-5-5-1 5-1zM62 9h2v2h-2zM104 21h2v2h-2zM87 33h2v2h-2zM128 8l1 4 4 1-4 1-1 4-1-4-4-1 4-1zM226 16h2v2h-2zM206 32h2v2h-2z" />
);
const gulls = (
  <path fill="none" stroke={ink} strokeWidth="2" d="M0 5q6-2 10 3 2-6 10-7m1 13q5-2 8 2 2-5 7-5" />
);
const pines = (
  <path d="M0 54 11 31H6L16 11l10 20h-5l11 23H18v6h-4v-6ZM25 54l8-15h-4l8-15 8 15h-4l8 15H39v6h-4v-6Z" />
);

const spines: [number, number, number, string, number?][] = [
  [5, 68, 15, ink], [22, 56, 13, red], [35, 72, 20, paper], [55, 62, 16, gold],
  [73, 51, 15, blue], [107, 67, 16, red, -15], [203, 61, 14, gold], [218, 73, 18, ink],
];

export const works: Record<string, ReactNode> = {
  drums: (
    <g>
      {ground(gold)}
      <circle cx="53" cy="39" r="73" fill={red} />
      <path d="M148 17c0-23 49-9 49 1s-21 7-15-3S212 3 247 26M73 105q-3 15-24 19" fill="none" stroke={ink} strokeWidth="5" />
      <g transform="translate(119 59) rotate(-8)">
        <rect x="-78" y="-35" width="172" height="89" rx="8" fill={rust} />
        <rect x="-86" y="-44" width="172" height="93" rx="7" fill={ink} />
        <rect x="-86" y="-44" width="172" height="86" rx="7" fill={paper} />
        <path d="M-86-8H86v44H-86z" fill={blue} />
        <rect x="-78" y="-36" width="56" height="21" rx="3" fill={ink} />
        <path d="M-74-25h10l4-7 5 13 6-10 5 4h16" stroke={jade} strokeWidth="2.5" fill="none" />
        {[-5, 18, 41, 64].map((x, i) => (
          <g key={x} transform={`translate(${x} -25) rotate(${i * 50 - 70})`}>
            <circle r="9" fill={i === 3 ? red : ink} />
            <path d="M-1-9H1V-2H-1z" fill={paper} />
          </g>
        ))}
        {[red, gold, paper, paper, jade, jade, red, red].map((color, i) => (
          <g key={i} transform={`translate(${i * 20 - 78} -2)`}>
            <rect width="16" height="35" rx="3" fill={ink} />
            <rect width="16" height="14" rx="2" fill={i % 3 === 0 ? gold : paper} />
            <rect y="18" width="16" height="14" rx="2" fill={color} />
          </g>
        ))}
      </g>
    </g>
  ),
  trains: (
    <g>
      {ground(ink)}
      {stars}
      <circle cx="174" cy="37" r="29" fill={paper} />
      <path d="M0 56 41 25l23 18 12-6 28 17 32-19 24 11 25-8 18 11 37-25v96H0z" fill={plum} />
      <path d="M0 40 56 62l28-11 38 11 35-13 30 10 53-18v79H0z" fill={blue} />
      <path d="M0 78h240v42h-16a21 21 0 0 0-42 0h-15a21 21 0 0 0-42 0h-15a21 21 0 0 0-42 0H53a21 21 0 0 0-42 0H0z" fill={ink} />
      <path d="M175 71 240 52v31z" fill={gold} />
      <path d="M0 53h141q13 0 21 7l19 15q5 7-5 7H0z" fill={paper} />
      <path d="M0 58h151l17 11H0z" fill={ink} />
      <path d="M0 72h177l5 4H0z" fill={red} />
      {Array.from({ length: 10 }, (_, i) => <rect key={i} x={i * 14 - 5} y="60" width="10" height="7" rx="1" fill={i % 4 === 1 ? blue : gold} />)}
      <path d="M139 58h6l6 11h-7zM48 53h4v29h-4zM104 53h4v29h-4zM0 84h240v2H0z" fill={blue} />
      <circle cx="176" cy="72" r="3" fill={paper} />
      <g fill={ink} transform="translate(197 39)">{pines}</g>
    </g>
  ),
  tides: (
    <g>
      {ground("#F6D6A4")}
      <circle cx="173" cy="44" r="33" fill={red} />
      <g transform="translate(110 14)">{gulls}</g>
      <path d="m148 73 37-11 17 1 38-21v43h-92z" fill={blue} />
      <path d="M0 72h240v48H0z" fill={jade} />
      <path d="M0 58C49 48 52 5 104 22c23 7 28 32 20 42-7-22-38-16-30 6s61 32 99 11l47-10v49H0z" fill={teal} />
      <path d="M0 84c34-3 48-38 75-44-35 22-18 59 35 65-19-8-43-25-37-44 3 31 51 50 106 39l61-16v36H0z" fill={ink} />
      <path d="M0 70c28-7 40-28 64-35C33 50 34 66 0 77zm6 46q15-9 28-29-3 27 33 29z" fill={jade} />
      <path d="M0 58q24-2 48-26 13-22 35-19 17-8 31 4 20 5 18 24 11 17-6 26l-6-4q-5-14-19-11 1-7 12-6-6-9-24-4 1-9 13-11C57 20 52 62 0 62z" fill={paper} />
      <path d="M0 110q31-19 68-5-35-23-68-8zm110 4q27-5 58-19 25-15 72-13v5q-40 0-62 13-35 17-68 14zM166 78h26v3h-26z" fill={paper} />
      <g fill={paper}><circle cx="138" cy="41" r="4" /><circle cx="145" cy="53" r="2" /><circle cx="111" cy="59" r="3" /></g>
    </g>
  ),
  palette: (
    <g>
      {ground("#F6BAA8")}
      <path d="M0 0h58L0 77zM240 20 135 120h105z" fill={red} />
      <path d="M61 126 197-9h26L96 126z" fill={gold} />
      <g transform="rotate(-17 94 60)">
        <path d="M32 58C30 17 90 3 136 25q48 36-2 61l-19 6q-5 2-5 12C111 143 33 119 32 58Z" fill={rust} />
        <path fill={paper} fillRule="evenodd" d="M28 52C27 7 95-5 136 21q41 26 5 51c-15 10-44 6-39 25 6 24-76 9-74-45ZM80 79a10 10 0 1 0 20 0 10 10 0 1 0-20 0Z" />
        <circle cx="54" cy="69" r="11" fill={gold} />
        <circle cx="52" cy="39" r="11" fill={red} />
        <circle cx="81" cy="24" r="12" fill={plum} />
        <circle cx="111" cy="32" r="11" fill={blue} />
        <circle cx="130" cy="58" r="12" fill={teal} />
      </g>
      <g transform="translate(157 68) rotate(37)">
        <path d="M-6 3H6L3 77q-3 7-6 0z" fill={ink} />
        <path d="M-8-12H8L6 10H-6Z" fill={jade} />
        <path d="M-7 4H7V7H-7Z" fill={paper} />
        <path d="M-8-11C-26-29 3-37-5-58 2-52 27-34 8-11Z" fill={ink} />
        <path d="M-5-58Q19-38 11-27Q5-38-9-27c5-12 8-16 4-31Z" fill={teal} />
      </g>
    </g>
  ),
  bookshelf: (
    <g>
      {ground(teal)}
      <path d="M0 0h240v15H0zM0 99h240v21H0z" fill={ink} />
      <path d="M0 0h240v6H0zM0 98h240v8H0z" fill={sand} />
      <path d="M0 15h159L84 98H0z" fill={jade} />
      {spines.map(([x, h, w, fill, angle = 0]) => (
        <g key={x} transform={`translate(${x} 98) rotate(${angle})`}>
          <rect y={-h} width={w} height={h} rx="2" fill={fill} />
          <path d={`M2 -9h${w - 4}M2 ${8 - h}h${w - 4}`} stroke={fill === paper ? red : paper} strokeWidth="3" />
        </g>
      ))}
      <path d="M35 32h20v7H35zm0 49h20v4H35z" fill={red} />
      <path d="M163 98h-42v-9h42Z" fill={gold} />
      <path d="M163 89h-37V79h37z" fill={paper} />
      <path d="M151 98q-13-3-13-23 0-13 13-21l-1-21 13 10h14l13-10-1 22q15 22 3 43z" fill={ink} />
      <path d="M166 98h-29q-17 0-17-12" fill="none" stroke={ink} strokeWidth="7" strokeLinecap="round" />
      <path d="m166 58 4 4 4-4z" fill={red} />
      <g fill={gold}><circle cx="160" cy="53" r="4" /><circle cx="180" cy="53" r="4" /></g>
      <path d="M159 51h2v5h-2zm20 0h2v5h-2z" fill={ink} />
      <path d="M151 68q18 5 38 0" fill="none" stroke={red} strokeWidth="4" />
      <circle cx="170" cy="73" r="4" fill={gold} />
    </g>
  ),
  sundial: (
    <g>
      {ground(gold)}
      <circle cx="48" cy="32" r="22" fill={paper} />
      <path d="M0 57Q41 33 91 49T183 43L240 14V120H0Z" fill={red} />
      <path d="M0 79Q41 59 86 66c63 7 110-32 154-26v80H0z" fill={teal} />
      <path d="M0 63q43-6 132 18l108-19v58H0z" fill={ink} />
      <path d="M27 86Q12 60 28 29q14 33 4 57zm-13 9Q4 76 16 54q12 25 3 41zM203 74q-14-29 1-58 16 34 5 58zm15-2q-9-15 2-38 12 22 2 38z" fill={ink} />
      <ellipse cx="132" cy="94" rx="90" ry="28" fill={rust} />
      <ellipse cx="127" cy="84" rx="90" ry="28" fill={paper} />
      <g transform="translate(127 84) scale(1 .31)">
        <circle r="77" fill="none" stroke={sand} strokeWidth="3" />
        {Array.from({ length: 24 }, (_, i) =>
          <path key={i} d={i % 3 ? "M0-82v10" : "M0-82v21"} stroke={ink} strokeWidth={i % 3 ? 2 : 4} transform={`rotate(${i * 15})`} />)}
        <circle r="36" fill={gold} />
      </g>
      <path d="m97 84 47-3 56 18z" fill={teal} />
      <path d="M102 32 146 82 96 85Z" fill={ink} />
      <path d="m102 32 3 50-9 3Z" fill={red} />
      <g transform="translate(141 9) scale(.8)">{gulls}</g>
    </g>
  ),
  lighthouse: (
    <g>
      {ground(blue)}
      {stars}
      <path d="m69 31 171-18v39z" fill={sand} />
      <path d="m69 31 171-7v14z" fill={paper} />
      <path d="m0 71 42-11 38 10 39-2 47 7 39-7 35-12v64H0z" fill={ink} />
      <path d="M0 75h240v45H0z" fill={teal} />
      <path d="M122 80h34m21 25h56M92 96h68m23 17h24m-103-3h21m89-23h18" stroke={jade} strokeWidth="3" />
      <path d="M49 85 58 36h19l9 49z" fill={paper} />
      <path d="m56 48 23-5 2 12-28 6zm-5 23 32-7 2 12-36 8z" fill={red} />
      <path d="M68 36h9l9 49H74z" fill={ink} opacity=".35" />
      <path d="M53 36h29v4H53zm4-12h21v12H57zm-4 0 14-10 15 10zM65 70h5v12h-5z" fill={ink} />
      <path d="M60 26h6v9h-6zm9 0h6v9h-6z" fill={gold} />
      <path d="m0 50 32 25 37 2 18 7 20 1 4 11 22 19 23 5H0Z" fill={ink} />
      <path d="m0 50 24 29 45-2-37-4zM71 79l25 16-6-10zm15 17 20 24h9z" fill={red} />
      <path d="M156 92h50l-8 7h-35Z" fill={ink} />
      <path d="M177 89h-23l23-29zm5 0V50l18 39zM132 84h-15l15-18z" fill={paper} />
      <path d="M115 86h22l-5 4h-12z" fill={red} />
    </g>
  ),
  refuge: (
    <g>
      {ground(lilac)}
      <circle cx="103" cy="37" r="24" fill={gold} />
      <path d="m0 48 48-31 21 24 15-7 23 24 41-47 15 16 15-6 62 37v62H0z" fill={paper} />
      <path d="m0 48 48-31-9 21 10-7 13 18 14-4 18 14 13-1 41-47-10 27 9-5 4 9 10-4 13 6 4-23 62 37v62H0z" fill={plum} />
      <path d="m0 68 37-25 64 26 49-20 26 6 64-21v86H0z" fill={teal} />
      <g fill={ink}>
        <g transform="translate(197 11) scale(1.2)">{pines}</g>
        <g transform="translate(-13 14) scale(1.3)">{pines}</g>
      </g>
      <path d="M0 87q36-12 104-4 62 9 136-12v49H0Z" fill={paper} />
      <path d="M0 92q51 21 143-4l97 7v25H0z" fill={lilac} />
      <path d="M46 63l23-24 26 23v27H46Z" fill={red} />
      <path d="m95 62 39-3v26l-39 4zM108 29h9v16h-9zM62 69h12v20H62z" fill={ink} />
      <path d="m36 66 31-33h47l29 31H94L68 41 45 66z" fill={ink} />
      <path d="m35 65 31-34h50l30 32h-9l-25-26H68L41 66z" fill={paper} />
      <path d="M50 68h8v9h-8zm28 0h9v9h-9zm24 1h9v9h-9zm14 0h9v9h-9z" fill={gold} />
      <path d="m98 113 36-15 86 7-22 8Zm36-20h6v15h-6zm62-3h6v17h-6z" fill={ink} />
      <g transform="translate(143 65) skewX(-29)">
        <path d="M0 0h78v34H0z" fill={ink} stroke={paper} strokeWidth="2" />
        <path d="M19 1v32M39 1v32M59 1v32M1 17h76" stroke={lilac} strokeWidth="2" />
        <path d="M0 0h27L14 34H0Z" fill={lilac} opacity=".45" />
      </g>
    </g>
  ),
  metro: (
    <g>
      {ground(paper)}
      <path d="M56-10 15 31l33 33m136-76-43 43H77l-39 39v50M119 0v63L84 98v22M200 23v58l40 40m-41-85h41M0 94h49l25 26" stroke={sand} strokeWidth="2" fill="none" />
      <path d="M-5 32Q39 20 60 54c27 46 72 0 119 27q24 12 23 48" stroke={jade} strokeWidth="16" fill="none" />
      <path d="M0 77h66l50-50h62l29-29" stroke={red} strokeWidth="8" strokeLinejoin="round" fill="none" />
      <path d="M49 0v53l44 44h45l45-45h57" stroke={ink} strokeWidth="8" strokeLinejoin="round" fill="none" />
      <path d="M0 109h31l49-49h53l42 42h65" stroke={teal} strokeWidth="7" strokeLinejoin="round" fill="none" />
      <path d="m117 120 20-20V16L116-4" stroke={plum} strokeWidth="7" strokeLinejoin="round" fill="none" />
      {[[26, 77], [49, 18], [49, 49], [47, 93], [162, 27], [183, 52], [219, 52], [95, 97], [177, 102], [215, 102], [103, 60]].map(([x, y]) =>
        <circle key={`${x}:${y}`} cx={x} cy={y} r="3" fill={paper} />)}
      {[[71, 74], [137, 27], [137, 62], [137, 97], [154, 81]].map(([x, y]) =>
        <circle key={`${x}:${y}`} cx={x} cy={y} r="7" fill={paper} stroke={ink} strokeWidth="3" />)}
      <circle cx="71" cy="74" r="3" fill={red} />
    </g>
  ),
  reef: (
    <g>
      {ground(teal)}
      <path d="M0 0h240v14q-50-8-111 2-36 6-84-1L0 19z" fill={jade} />
      <path d="m134 12-55 99H30L115 9zm29-2-26 80h-16l33-79zM85 11 0 94V60l57-51z" fill={jade} opacity=".45" />
      <path d="M44 8h41M99 13h28m28-5h54" stroke={paper} strokeWidth="2" />
      <path d="M0 64q15-9 25 7 11 0 14 14 21-4 36 18 42 17 95-7l29-27 21 3 20-17v65H0z" fill={ink} />
      <path d="M25 121V84l-14-14V51m14 43 20-20V56M24 85V41m1 19 10-10V36m-10 75 29-19V77m-9-11 13-9v-9M25 103 6 89V79" fill="none" stroke={red} strokeWidth="6" strokeLinecap="round" strokeLinejoin="round" />
      <path d="M206 122V97l-13-15V63m13 43 19-16V76m-30 47-22-20V90m33 6V55l14-11V32m-14 40-12-19V43m13 43 11-11V64" stroke={jade} strokeWidth="7" strokeLinecap="round" strokeLinejoin="round" fill="none" />
      <g transform="translate(121 52) rotate(-8)">
        <path d="M-28 0q28-33 64 0Q8 38-28 0" fill={gold} />
        <path d="M-22 0-46-17l4 17-4 17Z" fill={red} />
        <path d="M-9-14-15-26q17-1 35 13L4-12zm6 27-9 15 29-12Z" fill={red} />
        <path d="M-11-14q-8 12 1 27l9 4q-9-21-1-33zm20-2Q1 3 12 17l8-5q-8-10-3-25z" fill={paper} />
        <circle cx="24" cy="-2" r="3" fill={ink} />
      </g>
      {[0, 1, 2].map(i =>
        <path key={i} d="M0 0Q12-11 22 0 12 11 0 0L-8 6V-6Z" fill={i === 1 ? paper : gold} transform={`translate(${165 - i * 31} ${i === 1 ? 93 : 84}) scale(-1 1)`} />)}
      <g stroke={paper} fill="none" strokeWidth="1.5">
        <circle cx="164" cy="42" r="3" /><circle cx="171" cy="31" r="5" /><circle cx="160" cy="23" r="2" />
      </g>
    </g>
  ),
  weave: (
    <g>
      {ground(ink)}
      {Array.from({ length: 28 }, (_, i) =>
        <path key={i} d={`M${6 + i * 8.5} 0v120`} stroke={sand} strokeWidth="2" />)}
      <path d="M0 5h240v10H0zm0 104h240v9H0z" fill={rust} />
      <path d="M0 5h240v3H0zm0 104h240v3H0z" fill={gold} />
      <path d="M0 37h240v63H0z" fill={red} />
      <path d="M0 34h240v7H0zm0 56h240v6H0z" fill={paper} />
      {[-1, 0, 1, 2, 3, 4].map(i => (
        <g key={i} transform={`translate(${30 + 60 * i} 65)`}>
          <path d="M-30-6h6v-6h6v-6h6v-6h6v-6H6v6h6v6h6v6h6v6h6V6h-6v6h-6v6h-6v6H6v6H-6v-6h-6v-6h-6v-6h-6V6h-6z" fill={i % 2 ? teal : ink} />
          <path d="M-18 0 0-18 18 0 0 18Z" fill={i % 2 ? paper : gold} />
          <path d="M-8 0 0-8 8 0 0 8Z" fill={red} />
        </g>
      ))}
      <path d="M0 28c40 45 93-42 149 6s55 1 98 0" stroke={gold} strokeWidth="4" fill="none" />
      <g transform="translate(167 37) rotate(12)">
        <path d="M-58 6q45-30 116 0-50 30-116 0" fill={ink} />
        <path d="M-58 0q46-33 116 0-45 33-116 0" fill={sand} />
        <rect x="-32" y="-10" width="64" height="20" rx="10" fill={ink} />
        <rect x="-22" y="-8" width="43" height="16" rx="6" fill={gold} />
        <path d="M-15-7v14m7-14v14m7-14v14M6-7V7m7-14V7" stroke={red} strokeWidth="2" />
      </g>
    </g>
  ),
  rover: (
    <g>
      {ground("#F59565")}
      <circle cx="178" cy="39" r="31" fill={paper} />
      <path d="M13 18h74m-6 7h30m79 9h50" stroke={gold} strokeWidth="3" />
      <path d="M0 39 21 24l21 6 27 25 17 1 23 10 54-11 16-14 11-1 16-11 34 1v90H0z" fill={red} />
      <path d="m0 39 21-15 12 24 31 16 32 9 57-10 35-12 18-22 34 1v90H0z" fill={rust} />
      <path d="M0 63q75 17 143 7 56-8 97 2v48H0Z" fill={red} />
      <path d="m94 90-59 30H9l77-32zm68 3-37 27H98l50-30z" fill={rust} />
      <path d="M160 97h-60l-20-9h80l47 7zM14 83l8-8 12 7zM197 114l13-10 15 1 14 10z" fill={ink} />
      <g stroke={ink} strokeWidth="5" fill="none">
        <path d="M142 62V29M85 85l21-19h32l19 20m-36-17v17" />
        <path d="M90 55 74 31m17 13V24" strokeWidth="2" />
      </g>
      <path d="M126 20h31v16h-31zm-49 32h83v14H77Z" fill={paper} />
      <path d="M136 22h23v12h-23zM74 49h47l-7 11H67Zm46 17h36v6h-36z" fill={ink} />
      <path d="M93 50v9m12-9v9m-24-9v9" stroke={paper} />
      <circle cx="144" cy="28" r="3" fill={gold} /><circle cx="153" cy="28" r="3" fill={red} />
      <path d="M93 26q6 22-16 17z" fill={paper} />
      <path d="M129 56h22v5h-22z" fill={rust} />
      {[84, 121, 158].map(x => (
        <g key={x}>
          <circle cx={x} cy="86" r="13" fill={ink} />
          <circle cx={x} cy="86" r="7" fill={paper} />
          <circle cx={x} cy="86" r="4" fill={rust} />
        </g>
      ))}
    </g>
  ),
};
