import type { ReactNode } from "react";
import { teamArt } from "./tryArcTeamArt";
import { works } from "./tryArcWorks";

// Original, local vector miniatures. The button next to each cover supplies its accessible name.
const light: Record<string, ReactNode> = {
  festival: <g>
    <path fill="#f58964" d="M0 0h240v120H0z"/>
    <circle cx="158" cy="61" r="44" fill="#ffda82"/>
    <path fill="#fca963" d="M0 40h58l32 3H0zM12 30h74l12 2H46zm139 11h89v3h-73zm-40 23 23 2H42l16-2z"/>
    <path fill="#bc4c54" d="m0 76 41-14 40 14 48 4 41-13 22-4 36-11 12 3v65H0z"/>
    <path fill="#713657" d="m0 64 28 17 42-1 35 6 54-5 41 2 40-19v56H0z"/>
    <path fill="#ffad63" d="M120 85h77l-27 4 3 3-44 3 5-6z"/>
    <g fill="#331e40">
      <path d="M14 109V50l52-19 53 22v55H14zm8-11h88V57H22z" fillRule="evenodd"/>
      <path d="M13 57h103v5H13zm13 3h7v22h-7zm72 0h7v22h-7zm-38 25h15v12H60zm-22 8h13v6H38zm40 0h13v6H78z"/>
      <circle cx="65" cy="79" r="4"/>
      <path d="M62 81h6l2 9H60z"/>
    </g>
    <path d="m37 62-7 32 30-7-17-25zm49 0L67 90l36 7-11-35z" fill="#ffe5a0" opacity=".65"/>
    <path d="M-10 5Q91 62 250 0" fill="none" stroke="#432442" strokeWidth="1.5"/>
    {[...Array(15)].map((_,i) => {
      const x=8+i*16, y=29.8-(x-110)**2/580;
      return <path key={x} d={`M${x} ${y}l9 ${(110-x)/30} -5 10z`} fill={["#fff3b1","#bf3c48","#443052"][i%3]}/>;
    })}
    <path fill="#281d3a" d="m0 99 72-4 74 9 94-17v33H0z"/>
    {Array.from({length:31},(_,i) => <circle key={i} cx={i*8} cy={99+5*Math.sin(i*2)+4*Math.cos(i*.38)} r={5+i%3} fill="#281d3a"/>)}
    <path d="m188 108-3-15-9-6m16 13 7-16m-166 15-6-16m21 19 6-14" stroke="#281d3a" strokeWidth="4" strokeLinecap="round"/>
  </g>,
  planetarium: <g>
    <path fill="#17254e" d="M0 0h240v120H0z"/>
    <circle cx="121" cy="128" r="115" fill="#293566"/>
    <circle cx="121" cy="128" r="75" fill="#424a86"/>
    <circle cx="176" cy="31" r="21" fill="#ffd797"/>
    <circle cx="168" cy="24" r="19" fill="#293566"/>
    {Array.from({length:50},(_,i) => <circle key={i} cx={i*67%240} cy={i*i*31%97} r={i%4===0 ? 1 : .55} fill="#c6e8fe"/>)}
    <g fill="none" stroke="#a1b5ef">
      <path d="M23 45 52 28l27 34 31-41 19 21 24 28-45-11 2-38M218 22l-5 35-20 8"/>
      <path d="M2 91Q106-28 238 92M28 0q68 89 198 88" opacity=".42" strokeDasharray="3 4"/>
    </g>
    {([[23,45],[52,28],[79,62],[110,21],[129,42],[108,59],[153,70],[218,22],[213,57],[193,65]] as const).map(([x,y]) =>
      <path key={x} fill="#fff1bc" d={`M${x} ${y-6}l1.5 4.5L${x+6} ${y}l-4.5 1.5-1.5 4.5-1.5-4.5L${x-6} ${y}l4.5-1.5z`}/>)}
    <path fill="#7063a2" d="m0 79 46-13 10 5 24 11 33-10 27 9 66-7 34-13v59H0z"/>
    <path fill="#101c37" d="m0 88 30-8 31 16 22-3 28 7 28-10 23 5 49-13 29 6v32H0z"/>
    <path fill="#ffa378" d="M0 106q63-15 128 0l-51 2 40 2-96 2 84 1 43 7H0z"/>
    <path fill="#101c37" d="M146 109h76v11h-76z"/>
    {[0,1,2,3,4,5].map(i=><path key={i} transform={`translate(${142+15*i} 110) scale(${1+i%3*.38})`} d="M0-24 6-11H3l6 8H2V6h-4V-3h-7l6-8h-3z" fill="#101c37"/>)}
  </g>,
  postcards: <g>
    <path fill="#64c8c0" d="M0 0h240v120H0z"/>
    <circle cx="144" cy="35" r="24" fill="#fff1b7"/>
    <path fill="#348c96" d="m0 46 37-3 51 9 15 7 32 2 38-2 34-15 33 8v68H0z"/>
    <path fill="#10627f" d="M0 71h240v49H0z"/>
    <path fill="#ffc16c" d="m0 87 81 3 36-5-14-4-37-4-42-21L0 33z"/>
    {([[8,21,29],[30,43,33],[61,54,23],[82,64,16],[42,62,20]] as const).map(([x,y,w],i)=>
      <g key={x} transform={`translate(${x} ${y})`}>
        <path fill={i%2?"#ffd98e":"#fff1c8"} d={`M0 0h${w}v31H0z`}/>
        <path fill="#ed6b44" d={`M-3 0 ${w/2} -9 ${w+3} 0zM${w} 0h7v31h-7z`}/>
        <path fill="#194760" d="M4 5h4v7H4zm8 0h4v7h-4zm-7 12h6v10H5z"/>
      </g>)}
    <path fill="#144653" d="m0 52 20 24 30 3 25 15 46 1-29 5-92 20zM48 54q-7-10 0-35 7 25 0 35zM16 71q-10-12 0-36 9 24 0 36z"/>
    <path fill="#fff2c7" d="m144 89 17-28v28zm20-21 12 21h-12zM119 97h81l-25 2h-58zm52 9h52l-40 2zM51 112h78l-24 2H43z"/>
    <path fill="#f97b4a" d="M142 91h37l-7 5h-24z"/>
    <g fill="none" stroke="#ffedbf" strokeWidth="1.6" transform="rotate(-17 210 30)">
      <circle cx="210" cy="30" r="19"/><circle cx="210" cy="30" r="15" strokeDasharray="2 2"/>
      <path d="M186 29q12-6 28 0t33 0m-61 5q12-6 28 0t33 0m-61 5q12-6 28 0t33 0"/>
    </g>
  </g>,
  pantry: <g>
    <path fill="#f1ca7d" d="M0 0h240v120H0z"/>
    <path fill="#f4dc9e" d="M0 12h240v4H0zm0 38h240v4H0zm20-50h4v100h-4zm38 0h4v100h-4zm38 0h4v100h-4zm38 0h4v100h-4zm38 0h4v100h-4zm38 0h4v100h-4z"/>
    <path fill="#d77d4e" d="M0 89h240v31H0z"/>
    <ellipse cx="126" cy="97" rx="100" ry="8" fill="#77363d"/>
    <path fill="#184e48" d="M55 35V9h14v26q12 5 13 16v42H42V51q0-12 13-16z"/>
    <path fill="#63a073" d="M44 88V52q0-10 13-13v41z"/>
    <path fill="#fff0b5" d="M42 54h40v25H42zM55 9h14v9H55z"/>
    <path fill="#214840" d="M137 73q-7-37 47-50-8 28-47 50zm-12-24q-30-13-24-41 32 7 24 41zm1 22q-9-54 18-61 15 21-18 61z"/>
    <path fill="#ffefd1" d="M79 57h84q0 37-42 37T79 57z"/>
    <path fill="#559483" d="M80 63h82l-3 7H83zm10 17h62q-27 30-62 0z"/>
    <circle cx="175" cy="80" r="21" fill="#bc3d29"/><circle cx="200" cy="89" r="16" fill="#f95b32"/>
    <path fill="#184e48" d="m158 58 16 4 3-12 4 12 13-2-12 8-7 6-3-8z"/>
    <ellipse cx="86" cy="94" rx="19" ry="13" fill="#ffae32" transform="rotate(-25 86 94)"/>
    <path fill="#184e48" d="M82 87Q59 88 62 73q16 0 20 14z"/>
  </g>,
  fossils: <g>
    <path fill="#244757" d="M0 0h240v120H0z"/>
    <path fill="#346373" d="M0 12 95 0h94L0 47zm240 25L0 110v10h54l186-52z"/>
    <path fill="#132f3f" d="M0 120V91l66-20 38 12 72-3 64-20v60z"/>
    {([[14,19],[38,6],[9,68],[33,109],[178,23],[210,42],[225,98],[147,105]] as const).map(([x,y]) =>
      <path key={x} transform={`translate(${x} ${y})`} fill="#528c91" d="m0 0 16-5 6 7-11 4z"/>)}
    <g transform="translate(101 61) rotate(15)">
      <path d="M8 48C-63 56-75-45-6-52 49-58 72-9 53 25L31 12C15 51-36 34-33-4Q-4 32 8 48Z" fill="#f5995b"/>
      <path d="M-1 4C-8-8 9-14 15-1 24 20-6 31-22 14-50-18-8-52 26-28 49-11 43 29 8 48" stroke="#ffdd9c" strokeWidth="10" fill="none"/>
      {Array.from({length:17},(_,i)=><path key={i} transform={`rotate(${i*16+76})`} stroke="#ffdd9c" strokeWidth="2.6" fill="none" d="M-4 30q8 6 2 17"/>)}
      <path d="M32 13Q14 47-17 42" stroke="#bb5d44" strokeWidth="4" fill="none"/>
    </g>
    <g transform="translate(186 94) rotate(26)" stroke="#d7bb88" fill="none" strokeWidth="2">
      <path d="M0 9V-50"/>{[0,1,2,3,4].map(i=><path key={i} transform={`translate(0 ${-i*9})`} d="M0 0Q-10-3-12-12 0-8 0 0Q10-3 12-12 0-8 0 0"/>)}
    </g>
  </g>,
  origami: <g>
    <path fill="#ba494e" d="M0 0h240v120H0z"/>
    <circle cx="129" cy="64" r="54" fill="#ed845a"/>
    <circle cx="129" cy="64" r="41" fill="#ffba72"/>
    {[0,1,2,3].map(i=><path key={i} d={`M0 ${78+i*10}q30-18 60 0t60 0t60 0t60 0`} stroke="#ea986f" strokeWidth="1.5" fill="none"/>)}
    <path d="M52 56 24 60l28-17 45 14 20-42 11 45 78-21-46 37-38 22-31-13z" fill="#f9dab8"/>
    <path d="m53 43 44 14 20-42 3 59zm75 17 78-21-63 33z" fill="#fff3d4"/>
    <path d="M93 60 30 14l86 27 28 43-20 15z" fill="#fff4e2"/>
    <path d="M30 14 112 57l12 42-18-22z" fill="#edb8a0"/>
    <path fill="#9c4644" d="m97 58 27 41-33-14zm27 41 20-15-4-6 20-2z"/>
    <path d="m176 25 17-12-6 13 14-4-18 9-10-8-7 1zM29 91l8-5-3 7 15-5-16 10-12-8-6 2z" fill="#ffead0"/>
  </g>,
};

const covers = { ...light, ...works, ...teamArt };
export function ExampleCover({ id }: { id: string }) {
  return <svg viewBox="0 0 240 120" aria-hidden="true" className="block aspect-[2] w-full transition-transform duration-300 group-hover:scale-[1.035] group-focus-visible:scale-[1.035]">{covers[id]}</svg>;
}
