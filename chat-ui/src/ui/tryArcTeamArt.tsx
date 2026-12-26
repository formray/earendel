import type { ReactNode } from "react";

// Two-colour shadows and broad silhouettes keep the plates legible at thumbnail size.
const ink = "#14213b", paper = "#fff1c6", gold = "#ffc459", coral = "#f46546";
const pine = "#103d42", jade = "#108677", mint = "#68d7be", lake = "#236f94";
const plum = "#352252", iris = "#70519e", rose = "#ef7391";

const sky = (fill: string) => <rect width="240" height="120" fill={fill} />;
const stars = (
  <g fill={paper}>
    <path d="M37 18l1 5 5 1-5 1-1 5-1-5-5-1 5-1zm164 26 1 4 4 1-4 1-1 4-1-4-4-1 4-1zM93 8l1 3 3 1-3 1-1 3-1-3-3-1 3-1z" />
    <path d="M8 38h2v2H8zM65 11h2v2h-2zM81 43h2v2h-2zM121 22h2v2h-2zM156 9h2v2h-2zM225 15h2v2h-2zM219 62h2v2h-2z" />
  </g>
);
const gulls = <path d="M0 5Q6 1 11 5Q15 0 23 0Q15 3 12 9Q8 5 0 5m25 7q4-3 8-1 2-4 9-5-6 3-8 8-3-3-9-2" />;
const clouds = <path d="M0 11h10Q13 1 25 6Q39-8 52 9h18v3H0zm76 4h27v2H76z" />;
const sprig = (
  <path d="M0 0q1-12-13-20Q-2-21 1-10q-2-19 6-24 6 13-3 26 8-11 17-9Q18-6 4-4L3 0Z" />
);

function container(x: number, y: number, color: string) {
  return (
    <g transform={`translate(${x} ${y})`} fill={ink}>
      <path d="M0 0h46v18H0z" fill={color} />
      <path d="M35 0h11v18H35zM0 16h35v2H0z" />
      <path d="M5 3v10m5-10v10m5-10v10m5-10v10m5-10v10m5-10v10" stroke={ink} strokeWidth="2" opacity=".35" />
      <path d="M38 3v11m5-11v11" stroke={color} />
    </g>
  );
}

function turbine(x: number, y: number, size: number, angle: number) {
  return (
    <g transform={`translate(${x} ${y}) scale(${size})`} fill={paper}>
      <path d="M-1 0h2l2 56h-6Z" />
      <path d="M0 0h1l2 56H0Z" fill={lake} />
      {[0, 120, 240].map(a => <path key={a} transform={`rotate(${a + angle})`} d="M-1 0-3-10Q-3-17 1-39L2-10 1 0Z" />)}
      <circle r="3" /><circle r="1.6" fill={lake} />
    </g>
  );
}

export const teamArt: Record<string, ReactNode> = {
  backstage: (
    <g>
      {sky(plum)}
      <path fill={iris} d="M45 8h13l99 92H77zm155 0h-13L75 100h109z" />
      <path fill={coral} d="M86 10h8l53 88H67zm81 0h9l5 88H87z" />
      <circle cx="127" cy="61" r="34" fill={gold} />
      <path fill={paper} d="M109 10h7l-4 84H85zm36 0h6l22 84h-28z" opacity=".5" />
      <path stroke={ink} fill="none" strokeWidth="3" d="M0 3h240M0 10h240M25 0v100M39 0v100M25 8l14 14-14 14 14 14-14 14 14 14-14 14" />
      {[52, 89, 113, 149, 173, 194].map(x => <g key={x} transform={`translate(${x} 12)`}><path fill={ink} d="M-6-4H6l-1 8H-5Z" /><ellipse cy="4" rx="4" ry="1.8" fill={paper} /></g>)}
      <g fill={ink}>
        <path d="M0 0h21v56L0 75zm240 0h-31v20l8 29 23 9zM0 90h240v30H0z" />
        <path d="M8 64h37v26H8zm190 1h32v25h-32zM60 90l6-9h16l4 9zm104 0 4-9h16l6 9z" />
        <circle cx="123" cy="45" r="6" />
        <path d="M118 50l11-1 10 10 12-6 2 4-15 9-7-4 1 10 10 18h-8l-10-15-9 15h-9l10-20-2-9-5 7-4-4zm-7 11 6-6 9 10 28-14 5-5 6 3-7 6-5 1-25 16q-7 11-17 3-6-6 0-14" />
        <path d="M104 90 98 51h14" fill="none" stroke={ink} strokeWidth="2" />
      </g>
      <path d="M0 94h240v26H0z" fill={iris} />
      <g fill={ink}>
        {[5, 24, 42, 63, 81, 102, 122, 144, 166, 189, 210, 231].map((x,i) => <circle key={x} cx={x} cy={105 + (i % 3) * 3} r="9" />)}
        <path d="M0 110h240v10H0zm38 5L28 85l-5-4v-7l4 3 5-2 2 9 15 31zm25 0 10-17 3-14 5-5 2 6-3 4-2 15-6 11zm101 0 8-24 6-3 2 5-4 3-3 19zm42 0-13-23-3-12 5-5 4 2-2 7 3 6 16 25z" />
      </g>
    </g>
  ),
  greenhouse: (
    <g>
      {sky(mint)}
      <circle cx="183" cy="35" r="27" fill={paper} />
      <g fill={paper} transform="translate(-12 14)">{clouds}</g>
      <path fill={jade} d="M0 67Q52 32 112 67T240 33v87H0z" />
      <path fill={pine} d="M0 48q15 4 20 24Q15 47 28 26q11 17 6 48 9-30 20-29l5 41h141q1-39 14-49 10 16 3 39l23-18v62H0Z" />
      <path fill={gold} d="M0 99q64-21 240-5v26H0Z" />
      <path fill={jade} d="M50 58 97 20l64 6 38 32v35l-54 9-95-5z" />
      <path fill={mint} d="M50 58 97 20l48 38v44l-95-5zm47-38 64 6 38 32h-54z" />
      <path fill={paper} d="M57 58 97 25l10 8-35 42V58zm57-36 17 2 46 34h-17zm-12 36h23L90 99H69z" opacity=".65" />
      {[67, 93, 120, 158, 181].map((x,i) => <g key={x} fill={i % 2 ? pine : jade} transform={`translate(${x} 92) scale(${i % 2 ? 1 : .8})`}>{sprig}</g>)}
      <path fill={coral} d="M57 87h21l-3 11H60zm52 1h22l-3 12h-16zm50-4h18l-3 12h-12z" />
      <path stroke={pine} strokeWidth="3" fill="none" strokeLinejoin="round" d="M50 97V58l47-38 64 6 38 32v35l-54 9zm47-77 48 38v44M50 58h149m-121 40V58m35 42V58m-16-38v38m31-35 45 35v40m-28-39 54-1" />
      <path fill={pine} d="M0 89q24-2 36 15 25-2 50 16H0zm240-5q-26 5-35 19-17-2-41 17h76z" />
      <g fill={jade} transform="translate(29 120) rotate(-23)">{sprig}</g>
      <g fill={jade} transform="translate(216 121) rotate(21) scale(1.3)">{sprig}</g>
    </g>
  ),
  bakery: (
    <g>
      {sky("#ac3932")}
      <path stroke={coral} strokeWidth="3" d="M0 15h240M0 37h240M0 59h240M0 81h240M28 0v15m42 0v22m-44 0v22m68-59v15m126 0v22" />
      <path d="M67 85V68a72 72 0 0 1 144 0v17z" fill={plum} />
      <path d="M80 80V70a59 59 0 1 1 118 0v10Z" fill={coral} />
      <path d="M91 80V70a48 48 0 1 1 96 0v10Z" fill={plum} />
      <path stroke={plum} strokeWidth="3" d="M139 8v17m-31-9 8 14m-29 8 14 9m-23 14 16 2m76-47-8 14m29 8-14 9m23 14-16 2" />
      <path fill={coral} d="M106 80q-6-17 11-32-3 14 5 14 21-15 12-35 25 18 17 38 15-5 13-22 17 17 13 37Z" />
      <path fill={gold} d="M121 80q-3-10 7-19-1 7 5 6 11-9 7-20 15 14 9 27l16-13q3 10-3 19Z" />
      <path fill={plum} d="M0 80h240v40H0z" />
      <path fill={gold} d="M0 87h240v33H0z" />
      <path fill="#ac3932" d="M0 110 240 93v4L0 116zm113 10 127-14v14z" />
      <ellipse cx="92" cy="97" rx="79" ry="13" fill={plum} />
      <path fill="#ac3932" d="M17 86C19 55 54 42 87 48s62 26 62 44c0 20-132 20-132-6" />
      <path fill={gold} d="M17 86C18 51 56 34 92 44s50 26 53 41C118 98 53 100 17 86" />
      <path fill={paper} d="M34 79Q37 47 64 46 47 58 34 79m25 7q6-41 32-41-16 13-32 41m31 1q8-30 25-31-8 7-25 31" />
      <path fill="#ac3932" d="M37 74q4-21 21-26L37 74m26 6q6-28 23-33L63 80m31 1q4-18 17-23L94 81" />
      <g transform="translate(167 94) rotate(53)" fill={paper}>
        <path d="M-1-8H1v42H-1zM0-15q-7-9 0-18 7 9 0 18" />
        {[-13,-5,3].map(y => <path key={y} transform={`translate(0 ${y})`} d="M-1 5q-10-2-10-12 10 3 10 12M1 5q10-2 10-12Q1-4 1 5" />)}
      </g>
    </g>
  ),
  observatory: (
    <g>
      {sky(plum)}
      {stars}
      <circle cx="191" cy="24" r="15" fill={paper} /><circle cx="197" cy="19" r="14" fill={plum} />
      <path fill={iris} d="M0 75 58 45l37 28 47-17 32 17 42-31 24 20v58H0Z" />
      <path fill={mint} d="m31 59 27-14 17 13-16-5-8 7 3-8zm154 6 31-23 16 13-15-6-5 9-2-6z" />
      <path fill={lake} d="M0 65 66 86l32-19 38 17 29-20 35 13 40-17v60H0Z" />
      <path fill={ink} d="M0 79q39-8 80 10l63 11q47-19 97-13v33H0Z" />
      <path fill={mint} d="M16 85V68a20 20 0 0 1 40 0v17Z" />
      <path fill={ink} d="M12 66h48v5H12zm4 5h24v16H16zm14-3q1-16 13-21l7 6q-8 4-9 15z" />
      <path stroke={paper} strokeWidth="4" d="m121 64-29 44m29-44 27 44m-27-44v48" />
      <path stroke={ink} strokeWidth="9" d="M121 67V49" />
      <g transform="translate(121 50) rotate(-26)">
        <path fill={ink} d="M-52-4h19v8h-19zm17-6h73v20h-73zM-22-17H3v4h-25z" />
        <path fill={mint} d="M-30-10h64v15h-64zM-48-5h7v10h-7z" />
        <path fill={paper} d="M-30-10h64v6h-64zm62-3h10v26H32z" />
        <path fill={ink} d="M-12-11h5v22h-5zm28 0h5v22h-5z" />
      </g>
      <circle cx="121" cy="65" r="8" fill={ink} /><circle cx="121" cy="65" r="4" fill={mint} />
    </g>
  ),
  harbor: (
    <g>
      {sky(gold)}
      <circle fill={paper} cx="150" cy="44" r="32" />
      <g fill={ink} transform="translate(17 19)">{gulls}</g>
      <path fill={coral} d="M0 65h21V49h4v16h8V36h7v29h16V53h11v13h19V48h6v16h72V51h10v12h17V40h5v24h44v30H0Z" />
      <path fill={lake} d="M0 81h240v39H0Z" />
      <path fill={paper} d="M90 95h68v2H90zm40 6h55v2h-55zm-27 4h35v2h-35zm40 6h13v2h-13z" />
      <g fill="none" stroke={ink}>
        <path strokeWidth="5" d="M46 96 79 31l34 65M55 77h49M31 31h158" />
        <path strokeWidth="2" d="M34 30 77 5l107 25M77 5v27l34 45M65 76l33-14H61l32-11H69m79-20v17l-18 10m28-27v17l14 10" />
      </g>
      <path fill={ink} d="M25 29h32v13H25zm42-11h23v13H67zm75 11h22v8h-22zm-22 28h63v4h-63zM0 92h110l-10 15H0zm161-9h79v19h-60z" />
      <path fill={mint} d="M71 21h15v6H71z" />
      {container(129, 60, coral)}
      {container(-7, 56, lake)}{container(-7, 74, coral)}{container(40, 74, mint)}
      {container(191, 48, mint)}{container(191, 66, coral)}
      <path fill={ink} d="M0 116h59v4H0zm65-7h25v2H65zm96 6h79v5h-79zm27-10h52v3h-52z" />
    </g>
  ),
  marathon: (
    <g>
      {sky(coral)}
      <path fill={ink} d="M240 0v65L90 120H0V0Z" />
      <path fill="none" stroke={gold} strokeWidth="2" d="M76 120Q240 90 224-8M125 120Q236 89 248 27M175 120q41-14 72-44" />
      <g transform="translate(73 60) rotate(-11)">
        <path fill={lake} d="M-64-70h37a27 27 0 0 0 54 0h30q-16 34 8 65v82H-66V-5q22-32 2-65" />
        <path fill="none" stroke={mint} strokeWidth="6" d="M-27-70a27 27 0 0 0 54 0m-91 0q20 34-2 65m123-65q-16 34 8 65" />
        <rect x="-45" y="-19" width="95" height="66" rx="4" fill={ink} />
        <rect x="-48" y="-23" width="95" height="66" rx="4" fill={paper} />
        <path fill={coral} d="M-48-11h95V0h-95zM-33 28l13-21h13l-13 21zm20 0L0 7h13L0 28z" />
        <path fill={ink} d="M7 28 20 7h13L20 28z" />
        {[-41,40].map(x => <g key={x} fill={ink}><circle cx={x} cy="-17" r="2" /><circle cx={x} cy="37" r="2" /></g>)}
      </g>
      <g transform="translate(160 66) rotate(21)">
        <path stroke={ink} strokeWidth="8" d="M0-32v-22M23-29l8-10" />
        <rect fill={gold} x="-10" y="-57" width="20" height="9" rx="2" />
        <circle cy="3" r="41" fill={ink} />
        <circle r="39" fill={gold} /><circle r="33" fill={ink} />
        {Array.from({ length: 12 }, (_,a) => <path key={a} transform={`rotate(${a*30})`} d="M0-29v5" stroke={paper} strokeWidth="2" />)}
        <path fill={coral} d="M0 0v-21a21 21 0 0 1 18 32Z" />
        <path stroke={paper} strokeWidth="3" d="M-7-4 23 14" /><circle r="4" fill={gold} />
      </g>
    </g>
  ),
  glider: (
    <g>
      {sky(lake)}
      <circle cx="181" cy="33" r="24" fill={gold} />
      <g fill={mint}>
        <g transform="translate(2 10)">{clouds}</g>
        <g transform="translate(176 25) scale(.8)">{clouds}</g>
        <path d="M0 100Q20 78 46 95q21-20 44 2 24-33 59-15 37-34 61-19l30-8v65H0Z" />
      </g>
      <path d="M0 82Q30 78 73 59M0 86Q37 80 73 59" stroke={paper} fill="none" strokeWidth="1.5" />
      <path fill={ink} d="M7 39h55L49 53 34 71l-9-15-9-3zm12 0 7-14 6 14 7-22 8 22 4-9 5 9z" />
      <path fill={mint} d="M7 39q19-7 55 0l-11 5h-36Z" />
      <path fill={lake} d="M15 44h19l-2 17-8-10z" />
      <path fill={ink} d="M147 83h83l-11 14-8 3-13 18-21-19-9 1zm26 1 11-27 8 21 9-30 11 30 5-11 9 17z" />
      <path fill={gold} d="M147 83q37-15 83 0l-11 5h-58Z" />
      <path fill={lake} d="M161 88h38l-1 30-21-19-9 1z" />
      <path fill={paper} d="M166 85h6v29l-6-3zM0 111q28-30 67-8 23-8 38 9 34-17 72 0 41-14 63 0v8H0Z" />
      <g transform="translate(119 54) rotate(-17)">
        <path fill={mint} d="M-12 0 42-31l8 1L11 0Z" />
        <path fill={coral} d="m32-25 10-6 8 1-9 7z" />
        <path fill={ink} d="M-58 1 2-6l12-1q12-8 22 1 20 1 24 7-3 6-37 7L-58 3Z" />
        <path fill={paper} d="M-55 1l-6-16h6l12 13 54-4h8L15 0h24l-4-6q20 0 25 6-16 7-48 5z" />
        <path fill={coral} d="m-60-12-1-3h6l6 7h-5zM-67 4l16-5h10l-18 7zM32 2h24L39 5H29z" />
        <path fill={ink} d="M-4 3h22l-69 41h-10z" />
        <path fill={paper} d="M-6 0h22l-68 42h-10Z" />
        <path fill={coral} d="m-50 33 12 1-14 8h-10z" />
      </g>
    </g>
  ),
  spotlights: (
    <g>
      {sky(ink)}
      <path fill={plum} d="M0 0h240v104H0z" />
      <path stroke={ink} strokeWidth="4" fill="none" d="M0 6h240M0 18h240M0 6l20 12L40 6l20 12L80 6l20 12 20-12 20 12 20-12 20 12 20-12 20 12 20-12" />
      <path fill={iris} d="M124 104H0L101 33l8 6zm-8 0h124L139 33l-8 6z" />
      <path fill={rose} d="m54 36 15-12 141 80H82z" />
      <path fill={mint} d="m186 36-15-12-141 80h128z" />
      <path fill={paper} d="M120 53 175 84l-17 20H82L65 84Z" />
      <ellipse cx="145" cy="104" rx="65" ry="9" fill={rose} />
      <ellipse cx="95" cy="104" rx="65" ry="9" fill={mint} />
      <ellipse cx="120" cy="104" rx="40" ry="7" fill={paper} />
      {[-1,1].map(side => (
        <g key={side} transform={`translate(120 0) scale(${side} 1)`} fill={ink}>
          <path d="M71 10h6v22H59v-4h12zm-47 4h5v9h-5z" />
          <g transform="translate(23 24) rotate(-34) scale(.58)">
            <path d="M-11-8h22V8l7 10H-18l7-10Z" /><ellipse cy="17" rx="15" ry="3" fill={iris} />
          </g>
          <g transform="translate(70 26) rotate(47)">
            <rect x="-14" y="-13" width="28" height="28" rx="5" />
            <path d="M-18 6h36v7l7 10-12-4h-26l-12 4 7-10Z" />
            <path fill={side < 0 ? rose : mint} d="M-12-7h4V4h-4zm5 0h2V4h-2zM-15 9h30v3h-30z" />
            <ellipse cy="18" rx="13" ry="3" fill={paper} /><circle r="3" fill={iris} />
          </g>
        </g>
      ))}
      <path fill={paper} d="M40 68h2v2h-2zm54 13h2v2h-2zm98-20h2v2h-2zM115 33h2v2h-2zm67 50h3v3h-3z" />
    </g>
  ),
  orrery: (
    <g>
      {sky(ink)}
      {stars}
      <ellipse fill={plum} cx="119" cy="108" rx="87" ry="9" />
      <g stroke={gold} fill="none">
        <ellipse cx="120" cy="53" rx="95" ry="25" />
        <ellipse cx="120" cy="53" rx="65" ry="17" />
        <ellipse cx="120" cy="53" rx="39" ry="11" />
      </g>
      <path fill={coral} d="M111 77h18v13l21 10v9H90v-9l21-10z" />
      <path fill={gold} d="M116 47h8v45l19 8H97l19-9zM87 102h66v5H87z" />
      <path stroke={gold} fill="none" strokeWidth="3" d="M36 43v18l84 20 71-15V33M86 45v13l34 13M66 74v12l54-5 41 2V66" />
      <path stroke={coral} strokeWidth="4" d="M109 73h22m-25 9h28m-25 5h22" />
      <circle cx="120" cy="40" r="24" fill={coral} />
      <circle cx="117" cy="37" r="21" fill={gold} />
      <path fill={paper} d="M99 40q0-19 20-22-15 6-20 22" />
      <circle cx="36" cy="42" r="11" fill={coral} />
      <circle cx="86" cy="44" r="6" fill={mint} />
      <circle cx="66" cy="72" r="13" fill={mint} />
      <path fill={plum} d="M72 61a13 13 0 0 1-12 23q18-4 12-23" />
      <circle cx="161" cy="66" r="7" fill={coral} />
      <g transform="translate(190 34) rotate(-24)">
        <circle r="15" fill={mint} />
        <path fill={plum} d="M-11 10Q11 14 9-12a15 15 0 1 1-20 22" />
        <path stroke={paper} fill="none" strokeWidth="3" d="M-15-4C-58 4 58 4 15-4" />
        <path stroke={gold} fill="none" strokeWidth="2" d="M-16-2C-66 9 66 9 16-2" />
      </g>
    </g>
  ),
  filmstrip: (
    <g>
      {sky(coral)}
      <path fill={gold} d="M0 0h210L0 77zM0 101l240-64v22L0 116z" />
      <path fill={plum} d="M0 119Q134 95 240 36v84H0Z" />
      <g transform="translate(66 99) rotate(-17)">
        <path fill={ink} d="M0-36h210v72H0Z" />
        {[0, 68, 136].map((x,i) => (
          <g key={x} transform={`translate(${x} 0)`}>
            <rect x="3" y="-24" width="62" height="48" rx="2" fill={[mint, gold, coral][i]} />
            <circle cx={29+i*6} cy={-11+i*5} r="9" fill={paper} />
            <path fill={coral} d="M3 10 21-4 36 7 52-10 65 0v24H3Z" />
            <path fill={plum} d="M3 7 16 0 28 9 44-1 65 11v13H3Z" />
            <path fill={mint} d="M3 13h62v11H3Z" />
            <path fill={paper} d="M24 15h18v2H24zm8 4h16v1H32z" />
            {[0,1,2,3,4,5].map(n => <path key={n} transform={`translate(${3 + n*11} 0)`} fill={paper} d="M0-33h7v5H0zM0 28h7v5H0z" />)}
          </g>
        ))}
      </g>
      <g transform="translate(60 58)">
        <circle cx="4" cy="5" r="48" fill={ink} />
        <circle r="47" fill={paper} /><circle r="43" fill={plum} /><circle r="40" fill={gold} />
        <circle r="11" fill={coral} /><circle r="7" fill={ink} /><circle r="3" fill={paper} />
        {[0,72,144,216,288].map(a => <g key={a} transform={`rotate(${a+10})`}>
          <circle cy="-26" r="11" fill={ink} />
          <path fill={paper} d="M-11-25a11 11 0 0 0 22 0q-10 14-22 0" />
          <circle cx="10" cy="-14" r="2" fill={plum} />
        </g>)}
      </g>
    </g>
  ),
  lanterns: (
    <g>
      {sky(plum)}
      <path fill={ink} d="M0 62 91 47l54 15 95-24v82H0Z" />
      {[10,5,0].map(offset => (
        <path key={offset} transform={`translate(0 ${offset})`} stroke={offset ? plum : iris} strokeWidth="6" strokeLinejoin="miter" fill="none"
          d="M-10 77 57 53l41 15-24 9 21 8 68-25 46 17-28 10 22 8 51-19M-8 92l51-19 22 8-29 11 51 19 43-16-14-5m-6 33 53-20 69 26M240 98l-24 9 32 12M-8 98l75 29M151 80l13 5-12 5M118 62l32-12 26 9" />
      ))}
      <path d="M-5 2Q104 28 246 2M0 14q24 14 50 16" stroke={ink} strokeWidth="2" fill="none" />
      {[[44,38,.68],[115,48,1.12],[192,24,.56]].map(([x,y,size]) => (
        <g key={x} transform={`translate(${x} ${y}) scale(${size})`}>
          <circle r="33" fill={coral} opacity=".16" />
          <circle r="26" fill={coral} opacity=".2" />
          <path stroke={gold} strokeWidth="1.5" d="M0-49v31M0 18v14" />
          <path fill={coral} d="M-9-18Q-28-3-9 18H9Q28-3 9-18Zm7 48h4l2 9h-8z" />
          <path fill={gold} d="M-6-18Q-17 0-6 18H6Q17 0 6-18Z" />
          <path fill={paper} d="M-1-18Q-8 0-1 18H1Q8 0 1-18Z" />
          <path fill={ink} d="M-10-21h20v4h-20zm0 38h20v4h-20z" />
          <path stroke={coral} d="M-16-7q16 4 32 0m-32 13q16 4 32 0" />
        </g>
      ))}
      <path fill={gold} d="M21 53h3v3h-3zm43-27h2v2h-2zm11 34h3v3h-3zm10-38h2v2h-2zm69 13h3v3h-3zm11 18h2v2h-2zm55-19h3v3h-3z" />
    </g>
  ),
  windfarm: (
    <g>
      {sky(mint)}
      <circle cx="55" cy="42" r="27" fill={gold} />
      <g transform="translate(-18 37)" fill={paper}>{clouds}</g>
      <g transform="translate(186 16) scale(.8)" fill={paper}>{clouds}</g>
      <g transform="translate(81 16)" fill={pine}>{gulls}</g>
      <path fill={lake} d="M0 73q30-18 66-8t59 0l38-12 77 22v45H0Z" />
      <path fill={paper} d="M0 78h77v2H0zm43 6h64v2H43zM5 89h62v2H5z" />
      {turbine(87, 49, .53, 8)}
      {turbine(46, 56, .42, -32)}
      <path fill={jade} d="M0 102Q52 75 110 74T240 56v64H0Z" />
      {turbine(201, 49, .64, -17)}
      {turbine(146, 41, 1.07, 32)}
      <path fill={pine} d="M0 84q48 1 109 26 48-15 131-31v41H0Z" />
      <path fill={gold} d="M0 111q57-21 94-12-43 1-70 21H0zm97 9q38-19 112-30-68 19-87 30z" />
      <g transform="translate(217 119) rotate(19) scale(.8)" fill={jade}>{sprig}</g>
      <g transform="translate(196 120) scale(.48)" fill={mint}>{sprig}</g>
    </g>
  ),
};
