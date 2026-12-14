/**
 * The approved sky shaders, copied from the design snapshot EAR-131-UX01-approved-v1.html (sha256
 * 30d145431f3c5d37713e6be3a7ea2e1efea72a46f4c007f6b53f700ced5f3ead, docs/design/setup-screen.md)
 * character for character, without the Orbite branch (variant 1), which is not an option.
 */
export const VERTEX = "attribute vec2 a; void main(){gl_Position=vec4(a,0.,1.);}";

export const FRAGMENT = `precision mediump float;
uniform vec2 resolution;uniform float time;uniform float variant;
float hash(vec2 p){return fract(sin(dot(p,vec2(127.1,311.7)))*43758.5453);}
float noise(vec2 p){vec2 i=floor(p),f=fract(p);f=f*f*(3.-2.*f);return mix(mix(hash(i),hash(i+vec2(1,0)),f.x),mix(hash(i+vec2(0,1)),hash(i+vec2(1,1)),f.x),f.y);}
float fbm(vec2 p){float v=0.,a=.52;mat2 m=mat2(.8,.6,-.6,.8);for(int i=0;i<5;i++){v+=a*noise(p);p=m*p*2.04+vec2(13.7,8.2);a*=.5;}return v;}
vec3 stars(vec2 p,float scale,float speed){vec2 pos=p*scale+vec2(time*speed,0.);vec2 id=floor(pos),f=fract(pos)-.5;float rnd=hash(id);vec2 offset=vec2(hash(id+2.),hash(id+5.))*.65-.325;float r=length(f-offset);float star=(1.-smoothstep(.005,.048,r))*step(.975,rnd);return vec3(.73,.84,1.)*star*(.3+.7*hash(id+7.));}
void main(){vec2 uv=gl_FragCoord.xy/resolution;float aspect=resolution.x/resolution.y;vec2 p=vec2(uv.x*aspect,uv.y);float t=time*.055;vec3 col=vec3(.028,.051,.088);
if(variant<.5){vec2 q=p*2.15;vec2 warp=vec2(fbm(q+vec2(t*.27,t*.08)),fbm(q+vec2(6.2,-t*.22)));float n=fbm(q+warp*2.8+vec2(-t*.2,t*.1));float filament=fbm(q*2.+warp*3.+vec2(t*.1,0.));float band=exp(-pow((uv.y-.56-.2*sin(uv.x*4.8+n*2.5))/.31,2.));float glow=smoothstep(.25,.78,n)*band;vec3 teal=vec3(.12,.42,.47),copper=vec3(.74,.34,.20);float warm=smoothstep(.32,.8,uv.x+uv.y*.12+noise(q)*.15);col+=mix(teal,copper,warm)*glow*.94;col+=vec3(.74,.58,.37)*pow(max(0.,filament*glow),2.)*.9;col*=.78+.28*filament;}
else{vec2 q=p; q.x+=t*.16;q.y+=t*.045;float n=fbm(q*3.);float lane=uv.y-.42-(uv.x-.5)*.6;float band=exp(-pow((lane+(n-.5)*.28)/.20,2.));float cloud=fbm(q*5.+vec2(fbm(q*2.),t*.12));col+=mix(vec3(.23,.18,.48),vec3(.48,.54,.67),cloud)*band*cloud*.9;col+=vec3(.43,.32,.60)*exp(-abs(lane)/.07)*cloud*.15;vec2 dotp=(p+vec2(t*.025,t*.009))*155.;vec2 id=floor(dotp),f=fract(dotp)-.5;float dust=(1.-smoothstep(.025,.10,length(f)))*step(.80,hash(id))*band;col+=vec3(.69,.70,.83)*dust*.65;}
float travel=variant>1.5?.06:0.;col+=stars(p,51.,travel)+stars(p+vec2(8.,2.),91.,travel*.55)*.55;float vignette=1.-.34*length((uv-.5)*1.1);col*=vignette;gl_FragColor=vec4(col,1.);}`;
