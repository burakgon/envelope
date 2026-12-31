import { hears } from './ears';
import { after, calm, now, run, stop } from './clock';
import { h } from './dom';
import { Liquid } from './liquid';
import { Spring, clamp, smooth } from './spring';
import { win } from './win';

// The paintings are not still. There is wind in the hair and in the coats, the strands in the beard glow, and the line of
// light in the dark face looks at whoever is looking. Where all of that is, is written down here, in parts of the picture.

type Blob = [x: number, y: number, rx: number, ry: number, much: number, toX?: number, toY?: number];
type Place = [x: number, y: number, rx: number, ry: number];
export interface Scene {
  file: string; w: number; h: number; wind: Blob[]; glow: Blob[]; eyes: [number, number, number, number]; near: Blob[]; trail?: [number, number]; storm?: number; text: string; says?: string;
  /** Where its light comes from, if it isn't the face. */
  from?: [number, number];
  /** What hangs heavy on a hand, how much it swings, and that hand. */
  hangs?: [x: number, y: number, rx: number, ry: number, much: number]; hold?: [number, number];
  /** A net full of small lights. */
  net?: Place;
  /** Where the wet ground begins, with the lights of the city along it. */
  wet?: number;
  /** It is as round as the box in front of a task, and is ticked off like one. */
  round?: [x: number, y: number, r: number]; mark?: Mark;
  /** How much of its upper edge fades. */
  top?: number;
}
/** What is painted on something: a picture of the paint alone and where that lies, the way of the brush (it begins, it turns, it ends), how
    wide that is to each side, and where the paint runs down afterwards. */
interface Mark { file: string; box: Place; way: [number, number][]; wide: number; runs: [x: number, from: number, to: number][] }
const W = 1672;
const H = 941;
const s = (o: Partial<Scene> & { file: string; text: string }, w: number, h2: number): Scene => {
  const f = (b: Blob): Blob => [b[0] / w, b[1] / h2, b[2] / w, b[3] / h2, b[4], b[5] ?? 1, b[6] ?? 0];
  const e = o.eyes ?? [0, 0, 0, 0];
  const at = (p?: [number, number]): [number, number] | undefined => p && [p[0] / w, p[1] / h2];
  const place = (p?: Place): Place | undefined => p && [p[0] / w, p[1] / h2, p[2] / w, p[3] / h2];
  const { hangs, wet, round, mark } = o;
  return {
    w: W, h: H, says: '', ...o, wind: (o.wind ?? []).map(f), glow: (o.glow ?? []).map(f), near: (o.near ?? []).map(f), eyes: [e[0] / w, e[1] / h2, e[2] / w, e[3] / h2], trail: at(o.trail), from: at(o.from), hold: at(o.hold), net: place(o.net),
    hangs: hangs && [...place(hangs.slice(0, 4) as Place)!, hangs[4]], wet: wet && wet / h2, round: round && [round[0] / w, round[1] / h2, round[2] / w],
    mark: mark && { file: mark.file, box: place(mark.box)!, way: mark.way.map((p) => at(p)!), wide: mark.wide / h2, runs: mark.runs.map(([x, a, b]) => [x / w, a / h2, b / h2]) },
  };
};
export const scenes = {
  pushing: s({ file: 'pushing', text: 'Pushing the envelope.', eyes: [502, 70, 519, 70], wind: [[492, 62, 20, 14, 1.1, -1, -0.2], [418, 116, 60, 26, 2.6, -1, 0.1]], near: [[510, 120, 90, 80, 0.6]], glow: [[996, 123, 60, 60, 0.35]] }, 1100, 619),
  caught: s({ file: 'caught', text: 'All caught up.', eyes: [402, 69, 438, 69], wind: [[452, 42, 38, 24, 1.5, 1, -0.3], [574, 335, 74, 62, 2.6, 1, 0.1], [372, 410, 60, 40, 1.2, -1, 0.1]], glow: [[628, 98, 15, 24, 1]], near: [[425, 250, 150, 260, 0.8], [700, 230, 190, 260, 0.45]], trail: [193, 131] }, 900, 506),
  wait: s({ file: 'wait', text: 'They can wait.', eyes: [924, 279, 973, 281], wind: [[985, 250, 48, 26, 1.3, 1, -0.2], [862, 505, 62, 46, 1.8, -1, 0.1]], glow: [[428, 188, 14, 24, 1]], near: [[430, 320, 130, 220, 0.5], [860, 420, 240, 190, 0.9]] }, 1100, 619),
  nowhere: s({ file: 'nowhere', text: 'Not here either.', eyes: [440, 342, 470, 343], wind: [[402, 312, 40, 20, 1.3, -1, -0.2], [215, 440, 70, 36, 1.5, -1, 0], [930, 200, 180, 60, 0.4]], glow: [[187, 104, 14, 24, 1], [560, 350, 160, 34, 0.55]], near: [[180, 260, 130, 240, 0.6], [340, 400, 200, 110, 0.9]] }, 1100, 619),
  nobody: s({ file: 'nobody', text: 'Nobody gets past.', eyes: [215, 207, 256, 210], wind: [[258, 178, 38, 20, 1.1, 1, -0.2], [110, 440, 60, 60, 1, -1, 0]], glow: [[554, 122, 15, 24, 1]], near: [[550, 280, 130, 270, 0.7], [230, 340, 180, 200, 0.4]], storm: 735 / 1100 }, 1100, 619),
  stars: s({ file: 'net', text: 'It was a clear night.', eyes: [328, 134, 361, 133.5], from: [770, 347], wind: [[352, 105, 44, 23, 1.4, 1, -0.2], [198, 417, 70, 64, 2.2, -1, 0.1], [396, 430, 24, 60, 0.9, 1, 0.2]], near: [[335, 330, 110, 260, 0.8], [545, 320, 110, 260, 0.8]], glow: [[545, 157, 13, 30, 1], [447, 470, 26, 26, 0.8], [753, 511, 100, 16, 0.4]], net: [770, 347, 165, 150], hangs: [770, 347, 165, 150, 1], hold: [603, 150] }, 1100, 619),
  done: s({
    file: 'done', text: 'Consider it done.', eyes: [594, 351.3, 636, 351.3], from: [836, 330], top: 0.03, wind: [[640, 322, 52, 34, 1.4, 1, -0.15], [450, 690, 110, 80, 2.2, -1, 0.1], [714, 690, 50, 70, 1.2, 1, 0.1]], near: [[610, 560, 150, 300, 0.8], [1060, 560, 150, 300, 0.8]],
    glow: [[1052, 395, 26, 48, 1], [848, 740, 70, 110, 0.3], [836, 330, 300, 300, 0.05]], hangs: [1175, 668, 66, 66, 3.4], hold: [1171, 588], wet: 656, round: [836, 330.3, 288.2],
    mark: { file: 'done-ink', box: [684, 113, 356, 390], way: [[717, 296], [797, 378], [1006, 145]], wide: 45, runs: [[813.5, 443, 494], [951.3, 253, 353]] },
  }, W, H),
  office: s({ file: 'office', text: 'Out of office.', eyes: [625, 77, 690, 78], wind: [[690, 40, 44, 28, 1.6, 1, -0.2], [850, 430, 90, 90, 2.4, 1, 0.1], [470, 430, 70, 90, 2.4, -1, 0.1]], glow: [[310, 370, 80, 150, 0.35]], near: [[670, 300, 260, 300, 1]] }, 1100, 619),
  dayoff: { ...s({ file: 'dayoff', text: 'Took the day off.', eyes: [134, 272, 184, 272], wind: [[190, 238, 40, 22, 1.4, 1, -0.2], [60, 640, 60, 70, 2, -1, 0.1], [215, 640, 50, 70, 1.6, 1, 0.1]], glow: [[325, 312, 18, 30, 1]], near: [[150, 480, 150, 320, 1], [340, 420, 160, 360, 0.6]] }, 505, 900), w: 941, h: 1672 },
} satisfies Record<string, Scene>;
export type SceneName = keyof typeof scenes;

const VERT = `#version 300 es
in vec2 p; out vec2 v; void main(){ v = p; gl_Position = vec4(p * 2. - 1., 0, 1); }`;
const FRAG = `#version 300 es
precision highp float;
in vec2 v; out vec4 o;
uniform sampler2D pic, mark; uniform float t, dawn, trail, storm, wild, much, wet, wide, ink, press, top; uniform vec2 look, size, from, hold, way[3]; uniform vec3 round_, runs[2]; uniform vec4 crop, eyes, net, hangs, box;
uniform vec4 wa[4], wb[4], ga[3], na[3]; uniform vec2 gb[3]; uniform float nb[3]; uniform vec2 tr;
float hash(vec2 p){ p = fract(p * vec2(123.34, 456.21)); p += dot(p, p + 45.32); return fract(p.x * p.y); }
float noise(vec2 p){ vec2 i = floor(p), f = fract(p); f = f*f*(3.-2.*f); return mix(mix(hash(i), hash(i+vec2(1,0)), f.x), mix(hash(i+vec2(0,1)), hash(i+vec2(1,1)), f.x), f.y); }
float blob(vec2 q, vec4 b){ vec2 d = (q - b.xy) / b.zw; return exp(-dot(d, d) * 1.4); }
// When the brush comes by here, on its way from 0 to 1: down, a turn, and up in one go. Each of its hairs is a little ahead or behind.
float when(vec2 p, vec2 a){
  vec2 one = (way[1] - way[0]) * a, two = (way[2] - way[1]) * a; float l1 = length(one), l2 = length(two); one /= l1; two /= l2;
  vec2 b = (p - way[0]) * a, e = (p - way[1]) * a; float off = dot(b, vec2(one.y, -one.x)); bool first = abs(off) < wide;
  float far = first ? dot(b, one) / l1 : dot(e, two) / l2; float hair = noise(vec2((first ? off : dot(e, vec2(two.y, -two.x))) * 230. + 40., far * 5. + (first ? 0. : 9.)));
  return max(0., .04 + .89 * (first ? .34 * (far + .13) / 1.63 : .34 + .66 * (far - .03) / .97) + (hair - .5) * .08);
}
void main(){
  vec2 q = crop.xy + vec2(v.x, 1. - v.y) * crop.zw; vec2 a = vec2(size.x / size.y, 1.);
  // It is heavy, and it hangs on one hand.
  if (hangs.z > 0.) { vec2 d = (q - hold) * a; q += vec2(-d.y, d.x) * (sin(t * .9) * .012 + sin(t * 1.43 + 1.) * .005) * much * wild * blob(q, hangs * vec4(1., 1., 1.5, 1.5)) / a; }
  vec2 u = q;
  float near = 0.; for (int i = 0; i < 3; i++) near += blob(q, na[i]) * nb[i];
  // It gives a little when it is pressed, as every round box does.
  if (press != 0.) u += (q - round_.xy) * press * .03 * smoothstep(1.02, .9, length((q - round_.xy) * a) / (round_.z * a.x)) * (1. - min(near * 1.3, 1.));
  u -= look * (.0035 + .0085 * min(near, 1.)); vec2 paint = u;
  for (int i = 0; i < 4; i++) {
    float b = blob(q, wa[i]); if (b < .004) continue;
    vec2 dir = wb[i].yz; float along = dot((q - wa[i].xy) / wa[i].zw, dir);
    float gust = .55 + .45 * sin(t * .43 + float(i) * 1.7) * sin(t * .27 + 2.);
    float w1 = sin(along * 3.2 - t * 3.1 + float(i) * 2.) + .5 * sin(along * 6.5 - t * 5.2 + q.y * 30.) + (noise(q * 26. - dir * t * 1.6) - .5) * 1.3;
    vec2 side = vec2(-dir.y, dir.x);
    u += (side * w1 * .0036 + dir * (w1 * .0016 - .001)) * wb[i].x * b * gust * wild * smoothstep(-1.5, .7, along) / a * a.x * vec2(1. / a.x, 1.);
  }
  if (storm > 0. && q.x > storm - .02) { float k = smoothstep(storm - .02, storm + .03, q.x); float n = noise(vec2(q.y * 60., floor(t * 24.))) ; u.x += (n - .5) * .0028 * k * wild * wild; u.y += (noise(vec2(q.x * 40., floor(t * 24.) + 9.)) - .5) * .002 * k; }
  float c = texture(pic, u).r;
  for (int i = 0; i < 3; i++) { float b = blob(q, ga[i]); float pulse = .5 + .5 * sin(t * 1.35 + float(i) * 2.) * sin(t * .83); c *= 1. + b * gb[i].x * (pulse * .75 - .12); }
  // Each of them twinkles for itself.
  if (net.z > 0.) {
    vec2 g = u * a * 13., f = fract(g) - .5; float own = hash(floor(g) + 3.1), when = fract(t * (.06 + own * .08) + own * 7.), pop = smoothstep(0., .05, when) * smoothstep(.3, .05, when) * exp(-dot(f, f) * 7.);
    c *= 1. + smoothstep(1.2, .95, length((q - net.xy) / net.zw)) * ((noise(u * a * 5. + vec2(t * .4, -t * .25)) - .5) * .5 + pop * .75 * smoothstep(.3, .8, c));
  }
  // Where the brush has been there is paint, and then that runs: the drop goes ahead, and draws its thread behind it.
  if (box.z > 0. && ink > 0.) {
    vec2 m = (paint - box.xy) / box.zw, dx = dFdx(m), dy = dFdy(m);
    if (m == clamp(m, 0., 1.)) {
      float on = smoothstep(0., .04, ink - when(paint, a));
      for (int i = 0; i < 2; i++) if (abs(paint.x - runs[i].x) < .0045 && paint.y > runs[i].y) { on = 1.; m.y += (runs[i].z - runs[i].y) / box.w * (1. - clamp((ink - 1.) * 1.3 - float(i) * .3, 0., 1.)); }
      c *= mix(1., textureGrad(mark, m, dx, dy).r, on);
    }
  }
  // Wet stones, and the lights of a city.
  if (wet > 0. && q.y > wet - .03) {
    float low = smoothstep(wet, wet + .05, q.y); c *= 1. + low * (noise(vec2(q.x * 44. + t * .5, q.y * 170.)) * noise(vec2(q.x * 37. - t * .43, q.y * 150. + 9.)) - .25) * 1.3;
    c *= 1. + smoothstep(.014, .006, abs(q.y - wet + .008)) * (noise(vec2(q.x * 190., t * 1.1)) - .45) * .9;
  }
  // The line of light in the face. It looks about, but it stays in there.
  if (eyes.z > 0.) {
    vec2 e0 = eyes.xy, e1 = eyes.zw; vec2 d = e1 - e0; float L = length(d * a); vec2 n = d * a / L; vec2 r = (q - e0 - look * (.0035 + .0085 * min(near, 1.))) * a; float s1 = dot(r, n) / L; float off = abs(dot(r, vec2(-n.y, n.x)));
    float g = clamp(.5 + look.x * .55, .12, .88); float lid = smoothstep(.0, .5, abs(fract(t / 6.7) - .5) * 40. - .0) ; float open = mix(.15, 1., lid);
    float in1 = smoothstep(-.12, .1, s1) * smoothstep(1.12, .9, s1); c += in1 * open * (exp(-off * 900.) * .5 + exp(-pow((s1 - g) * 5., 2.)) * (exp(-off * 700.) * .9 + exp(-off * 90.) * .16));
  }
  // What light there is comes from what happens.
  if (tr.x > 0.) { float onLine = smoothstep(.012, .0, abs(q.y - tr.y)) * step(q.x, tr.x + .005); float seen = smoothstep(trail + .001, trail - .02, q.x); c = mix(c, c * seen, onLine); c += onLine * smoothstep(.0035, 0., abs(q.y - tr.y)) * seen * .55 * smoothstep(1.6, .0, dawn); c += exp(-length((q - vec2(trail, tr.y)) * a) * 34.) * step(.001, trail) * step(trail, tr.x) * 1.1; }
  vec2 begins = tr.x > 0. ? tr : from.x > 0. ? from : eyes.z > 0. ? (eyes.xy + eyes.zw) * .5 : vec2(.5); float far = length((q - begins) * a);
  float lit = smoothstep(far * .8 - .02, far * .8 + .42, dawn * 1.9); c *= lit; c += lit * (1. - lit) * c * 3.;
  c = pow(max(c, 0.), .94) * 1.06; c += (hash(q * size + fract(t)) - .5) * .016 * lit * min(1., c * 24.);
  vec3 col = mix(vec3(0.), vec3(.945, .953, .965), c);
  // It is light, and what it falls on stays: so there is no edge and no box, whatever it lies on.
  float edge = smoothstep(0., .09, v.x) * smoothstep(1., .91, v.x) * smoothstep(0., .12, v.y) * smoothstep(1., 1. - top, v.y);
  o = vec4(col, max(col.r, max(col.g, col.b))) * edge;
}`;

const files = import.meta.glob<string>('../art/*.webp', { eager: true, query: '?url', import: 'default' });
const pics = new Map<string, Promise<HTMLImageElement>>();
export const load = (file: string) => {
  if (!pics.has(file)) {
    const i = new Image();
    i.src = files[`../art/${file}.webp`];
    const comes = i.decode().then(() => i);
    pics.set(file, comes);
    // Without a connection: it is asked for again the next time.
    comes.catch(() => pics.delete(file));
  }
  return pics.get(file)!;
};
/** Everything a scene is made of. */
export const parts = (s: Scene) => [s.file, ...(s.mark ? [s.mark.file] : [])].map(load);

export class Alive {
  readonly el: HTMLCanvasElement;
  readonly dawn = new Spring(0, [3.6, 1]);
  /** How far the light has run along its trail, in parts of the picture. */
  trail = 1;
  private gl: WebGL2RenderingContext | null;
  private at = new Map<string, WebGLUniformLocation | null>();
  private look = [new Spring(0, [4, 1]), new Spring(0, [4, 1])];
  private t = 40;
  private wild = new Spring(0, [1.6, 1]);
  private press = new Spring(0, [60, 0.9]);
  /** How far the brush is: at 1 it is through, and at 2 its paint has run down as far as it goes. */
  private ink = 0;
  private inked = false;
  private ready = false;
  private seen = true;
  /** When it was drawn last. */
  private last = 0;
  private ran = 1;
  private waits = () => {};
  /** `crop`: which part of the picture (x, y, width, height). */
  constructor(readonly scene: Scene, opt: { crop?: [number, number, number, number] } = {}) {
    this.el = h<HTMLCanvasElement>('canvas.alive', { role: 'img', 'aria-label': scene.text, style: { visibility: 'hidden' } });
    const gl = (this.gl = Liquid.slow ? null : this.el.getContext('webgl2', { alpha: true, premultipliedAlpha: true, antialias: false, powerPreference: 'high-performance', failIfMajorPerformanceCaveat: true }));
    if (!gl) {
      void this.flat(opt.crop ?? [0, 0, 1, 1]);
      return;
    }
    const prog = gl.createProgram()!;
    for (const [type, src] of [[gl.VERTEX_SHADER, VERT], [gl.FRAGMENT_SHADER, FRAG]] as const) {
      const sh = gl.createShader(type)!;
      gl.shaderSource(sh, src);
      gl.compileShader(sh);
      if (!gl.getShaderParameter(sh, gl.COMPILE_STATUS)) console.error(gl.getShaderInfoLog(sh));
      gl.attachShader(prog, sh);
    }
    gl.linkProgram(prog);
    gl.useProgram(prog);
    gl.bindBuffer(gl.ARRAY_BUFFER, gl.createBuffer());
    gl.bufferData(gl.ARRAY_BUFFER, new Float32Array([0, 0, 1, 0, 0, 1, 1, 1]), gl.STATIC_DRAW);
    gl.enableVertexAttribArray(0);
    gl.vertexAttribPointer(gl.getAttribLocation(prog, 'p'), 2, gl.FLOAT, false, 0, 0);
    const u = (n: string) => {
      if (!this.at.has(n)) this.at.set(n, gl.getUniformLocation(prog, n));
      return this.at.get(n)!;
    };
    this.u = u;
    const v4 = (n: string, i: number, v: number[]) => gl.uniform4fv(u(`${n}[${i}]`), v);
    const none = [-9, -9, 0.01, 0.01];
    for (let i = 0; i < 4; i++) {
      const b = scene.wind[i];
      v4('wa', i, b ? b.slice(0, 4) as number[] : none);
      v4('wb', i, b ? [b[4], b[5]!, b[6]!, 0] : [0, 1, 0, 0]);
    }
    for (let i = 0; i < 3; i++) {
      const g = scene.glow[i];
      v4('ga', i, g ? g.slice(0, 4) as number[] : none);
      gl.uniform2f(u(`gb[${i}]`), g ? g[4] : 0, 0);
      const n = scene.near[i];
      v4('na', i, n ? n.slice(0, 4) as number[] : none);
      gl.uniform1f(u(`nb[${i}]`), n ? n[4] : 0);
    }
    gl.uniform4fv(u('eyes'), scene.eyes[2] ? scene.eyes : [0, 0, 0, 0]);
    gl.uniform4fv(u('crop'), opt.crop ?? [0, 0, 1, 1]);
    gl.uniform2f(u('tr'), scene.trail?.[0] ?? 0, scene.trail?.[1] ?? 0);
    gl.uniform1f(u('storm'), scene.storm ?? 0);
    for (const n of ['from', 'hold'] as const) gl.uniform2fv(u(n), scene[n] ?? [0, 0]);
    gl.uniform4fv(u('net'), scene.net ?? [0, 0, 0, 0]);
    gl.uniform4fv(u('hangs'), scene.hangs?.slice(0, 4) ?? [0, 0, 0, 0]);
    gl.uniform1f(u('much'), scene.hangs?.[4] ?? 0);
    gl.uniform1f(u('wet'), scene.wet ?? 0);
    gl.uniform1f(u('top'), scene.top ?? 0.1);
    gl.uniform3fv(u('round_'), scene.round ?? [0, 0, 1]);
    const { mark } = scene;
    gl.uniform4fv(u('box'), mark?.box ?? [0, 0, 0, 0]);
    if (mark) gl.uniform2fv(u('way'), mark.way.flat()), gl.uniform3fv(u('runs'), mark.runs.flat()), gl.uniform1f(u('wide'), mark.wide), gl.uniform1i(u('mark'), 1);
    gl.uniform2f(u('size'), scene.w, scene.h);
    void Promise.all(parts(scene)).then((imgs) => {
      imgs.forEach((img, i) => {
        gl.activeTexture(gl.TEXTURE0 + i);
        gl.bindTexture(gl.TEXTURE_2D, gl.createTexture());
        gl.texImage2D(gl.TEXTURE_2D, 0, gl.R8, gl.RED, gl.UNSIGNED_BYTE, img);
        gl.generateMipmap(gl.TEXTURE_2D);
        for (const [k, v] of [[gl.TEXTURE_MIN_FILTER, gl.LINEAR_MIPMAP_LINEAR], [gl.TEXTURE_MAG_FILTER, gl.LINEAR], [gl.TEXTURE_WRAP_S, gl.CLAMP_TO_EDGE], [gl.TEXTURE_WRAP_T, gl.CLAMP_TO_EDGE]] as const) gl.texParameteri(gl.TEXTURE_2D, k, v);
      });
      this.ready = true;
      this.start();
    });
    new ResizeObserver(() => this.fit()).observe(this.el);
    // Several can come at once, and only the last one is still true.
    new IntersectionObserver((e) => ((this.seen = e.at(-1)!.isIntersecting), this.seen && this.start())).observe(this.el);
    this.deaf = hears('pointermove', this.see);
  }
  /** Without a graphics card it holds still. It is light all the same, and has no edge. */
  private async flat([x, y, w, hh]: [number, number, number, number]) {
    const on = this.el.getContext('2d');
    const [img, paint] = await Promise.all(parts(this.scene));
    if (!on) return;
    const W = (this.el.width = Math.round(Math.min(1120, img.width * w)));
    const H = (this.el.height = Math.round((W * img.height * hh) / (img.width * w)));
    on.drawImage(img, x * img.width, y * img.height, w * img.width, hh * img.height, 0, 0, W, H);
    if (paint) {
      const [bx, by, bw, bh] = this.scene.mark!.box;
      on.globalCompositeOperation = 'multiply';
      on.drawImage(paint, ((bx - x) / w) * W, ((by - y) / hh) * H, (bw / w) * W, (bh / hh) * H);
    }
    const all = on.getImageData(0, 0, W, H);
    const edge = (k: number, a: number, b: number) => Math.min(1, k / a, (1 - k) / b);
    for (let i = 0; i < all.data.length; i += 4) {
      const [px, py] = [((i / 4) % W) / W, Math.floor(i / 4 / W) / H];
      const light = all.data[i];
      all.data.set([241, 243, 246, light * edge(px, 0.09, 0.09) * edge(py, this.scene.top ?? 0.1, 0.12)], i);
    }
    on.putImageData(all, 0, 0);
    this.el.classList.add('still');
    this.el.style.visibility = '';
  }
  private u: (n: string) => WebGLUniformLocation = () => 0 as never;
  private deaf = () => {};
  private see = (e: PointerEvent) => {
    const b = this.el.getBoundingClientRect();
    this.look[0].go(clamp((e.clientX - b.left - b.width / 2) / win.w, -1, 1) * 1.6);
    this.look[1].go(clamp((e.clientY - b.top - b.height / 2) / win.h, -1, 1) * 1.2);
  };
  private fit() {
    const d = Math.min(2, devicePixelRatio);
    const [w, hh] = [Math.round(this.el.clientWidth * d), Math.round(this.el.clientHeight * d)];
    if (!w || !hh || (this.el.width === w && this.el.height === hh)) return;
    this.el.width = w;
    this.el.height = hh;
    this.gl?.viewport(0, 0, w, hh);
    this.draw();
  }
  start() {
    if (this.ready) run(this.step);
  }
  /** Wind. */
  gust() {
    this.wild.jump(1).go(0);
    this.start();
  }
  /** Whether it moves at all. */
  get lives() {
    return !!this.gl;
  }
  /** Somebody has a finger on what is round in it, or lets go of it. */
  presses(down: boolean) {
    if (!calm()) this.press.go(down ? 1 : 0, down ? [60, 0.9] : [30, 0.42]);
    this.start();
  }
  /** It is ticked off, or that is taken back. */
  ticks(on = !this.inked) {
    this.inked = on;
    if (calm()) this.ink = on ? 2 : 0;
    this.start();
  }
  /** Nobody has painted anything on it yet. */
  clean() {
    this.inked = false;
    this.ink = 0;
  }
  end() {
    stop(this.step);
    this.waits();
    this.deaf();
    this.gl?.getExtension('WEBGL_lose_context')?.loseContext();
    this.gl = null;
  }
  private step = (dt: number) => {
    this.waits();
    if (!this.gl || !this.seen || !this.el.isConnected) return false;
    // It has its own time: between two pictures of it others may have moved.
    if (this.last) dt = Math.min(0.1, Math.max(0, now() - this.last) / 1000);
    this.last = now();
    this.wild.step(dt);
    if (!calm()) this.t += dt * (1 + this.wild.x * 1.5);
    this.paint(dt);
    const all = [this.dawn, this.press, ...this.look];
    for (const s of all) s.step(dt);
    const runs = this.trail !== this.ran;
    this.ran = this.trail;
    this.draw();
    if (runs || (this.inked ? this.ink < 1 : this.ink > 0) || ![this.dawn, this.press, this.wild].every((s) => s.still(0.004))) return true;
    if (calm() && all.every((s) => s.still(0.001))) return ((this.last = 0), false);
    // Nothing but the wind goes, and a light that takes its time: thirty pictures a second show that, and all other time
    // belongs to what one does. It may lie there for hours, and behind something else as well.
    const goes = () => (this.el.checkVisibility?.({ visibilityProperty: true, opacityProperty: true }) === false ? void (this.waits = after(240, goes)) : this.start());
    this.waits = after(24, goes);
    return false;
  };
  /** Quick on its way down, slow where it turns, and quicker still on its way up: that is how everybody does it. Back it goes the same way. */
  private paint(dt: number) {
    const was = this.ink;
    if (!this.inked) this.ink = Math.max(0, was - dt * (was > 1 ? 12 : 4.6));
    else if (was < 1) this.ink = Math.min(1, was + dt * (was < 0.34 ? 2.8 - 1.6 * smooth(0.2, 0.34, was) : 1.2 + 2.9 * smooth(0.36, 0.6, was)));
    else this.ink = was + (2 - was) * (1 - Math.exp(-dt * 0.7));
    // It has gone through their coats.
    if (was < 1 && this.ink >= 1 && !calm()) this.gust();
  }
  private draw() {
    const { gl, u } = this;
    if (!gl || !this.ready) return;
    gl.uniform1f(u('t'), this.t);
    gl.uniform1f(u('dawn'), this.dawn.x);
    gl.uniform1f(u('trail'), this.trail);
    gl.uniform1f(u('ink'), this.ink);
    gl.uniform1f(u('press'), this.press.x);
    gl.uniform1f(u('wild'), 1 + this.wild.x * 2.2);
    gl.uniform2f(u('look'), this.look[0].x, this.look[1].x);
    gl.drawArrays(gl.TRIANGLE_STRIP, 0, 4);
    // Before the first picture there is nothing, not a black box.
    if (this.el.style.visibility) this.el.style.visibility = '';
  }
}
