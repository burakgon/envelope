import { hears } from './ears';
import { calm, run, stop } from './clock';
import { h } from './dom';
import { Liquid } from './liquid';
import { Spring, clamp } from './spring';

// The paintings are not still. There is wind in the hair and in the coats, the strands in the beard glow, and the line of
// light in the dark face looks at whoever is looking. Where all of that is, is written down here, in parts of the picture.

type Blob = [x: number, y: number, rx: number, ry: number, much: number, toX?: number, toY?: number];
type Place = [x: number, y: number, rx: number, ry: number];
export interface Scene {
  file: string; w: number; h: number; wind: Blob[]; glow: Blob[]; eyes: [number, number, number, number]; near: Blob[]; trail?: [number, number]; storm?: number; text: string; says?: string;
  /** Where its light comes from, if it isn't the face. */
  from?: [number, number];
  /** A net full of small lights, and the hand it hangs on. */
  net?: Place; hold?: [number, number];
  /** The hand on the cord of a lamp. A pull, and it is out. */
  cord?: Place;
}
const W = 1672;
const H = 941;
const s = (o: Partial<Scene> & { file: string; text: string }, w: number, h2: number): Scene => {
  const f = (b: Blob): Blob => [b[0] / w, b[1] / h2, b[2] / w, b[3] / h2, b[4], b[5] ?? 1, b[6] ?? 0];
  const e = o.eyes ?? [0, 0, 0, 0];
  const at = (p?: [number, number]): [number, number] | undefined => p && [p[0] / w, p[1] / h2];
  const place = (p?: Place): Place | undefined => p && [p[0] / w, p[1] / h2, p[2] / w, p[3] / h2];
  return { w: W, h: H, says: '', ...o, wind: (o.wind ?? []).map(f), glow: (o.glow ?? []).map(f), near: (o.near ?? []).map(f), eyes: [e[0] / w, e[1] / h2, e[2] / w, e[3] / h2], trail: at(o.trail), from: at(o.from), hold: at(o.hold), net: place(o.net), cord: place(o.cord) };
};
export const scenes = {
  pushing: s({ file: 'pushing', text: 'Pushing the envelope.', eyes: [502, 70, 519, 70], wind: [[492, 62, 20, 14, 1.1, -1, -0.2], [418, 116, 60, 26, 2.6, -1, 0.1]], near: [[510, 120, 90, 80, 0.6]], glow: [[996, 123, 60, 60, 0.35]] }, 1100, 619),
  caught: s({ file: 'caught', text: 'All caught up.', eyes: [402, 69, 438, 69], wind: [[452, 42, 38, 24, 1.5, 1, -0.3], [574, 335, 74, 62, 2.6, 1, 0.1], [372, 410, 60, 40, 1.2, -1, 0.1]], glow: [[628, 98, 15, 24, 1]], near: [[425, 250, 150, 260, 0.8], [700, 230, 190, 260, 0.45]], trail: [193, 131] }, 900, 506),
  wait: s({ file: 'wait', text: 'They can wait.', eyes: [924, 279, 973, 281], wind: [[985, 250, 48, 26, 1.3, 1, -0.2], [862, 505, 62, 46, 1.8, -1, 0.1]], glow: [[428, 188, 14, 24, 1]], near: [[430, 320, 130, 220, 0.5], [860, 420, 240, 190, 0.9]] }, 1100, 619),
  nowhere: s({ file: 'nowhere', text: 'Not here either.', eyes: [440, 342, 470, 343], wind: [[402, 312, 40, 20, 1.3, -1, -0.2], [215, 440, 70, 36, 1.5, -1, 0], [930, 200, 180, 60, 0.4]], glow: [[187, 104, 14, 24, 1], [560, 350, 160, 34, 0.55]], near: [[180, 260, 130, 240, 0.6], [340, 400, 200, 110, 0.9]] }, 1100, 619),
  nobody: s({ file: 'nobody', text: 'Nobody gets past.', eyes: [215, 207, 256, 210], wind: [[258, 178, 38, 20, 1.1, 1, -0.2], [110, 440, 60, 60, 1, -1, 0]], glow: [[554, 122, 15, 24, 1]], near: [[550, 280, 130, 270, 0.7], [230, 340, 180, 200, 0.4]], storm: 735 / 1100 }, 1100, 619),
  stars: s({ file: 'net', text: 'It was a clear night.', eyes: [328, 134, 361, 133.5], from: [770, 347], wind: [[352, 105, 44, 23, 1.4, 1, -0.2], [198, 417, 70, 64, 2.2, -1, 0.1], [396, 430, 24, 60, 0.9, 1, 0.2]], near: [[335, 330, 110, 260, 0.8], [545, 320, 110, 260, 0.8]], glow: [[545, 157, 13, 30, 1], [447, 470, 26, 26, 0.8], [753, 511, 100, 16, 0.4]], net: [770, 347, 165, 150], hold: [603, 150] }, 1100, 619),
  lamp: s({ file: 'lamp', text: 'Last one out.', eyes: [308, 240.8, 365, 240.2], from: [547, 215], wind: [[312, 208, 64, 32, 1.7, -1, -0.2], [180, 535, 84, 62, 2.2, -1, 0.1]], near: [[325, 430, 130, 260, 0.8], [800, 400, 160, 280, 0.8]], glow: [[779, 271, 24, 42, 1], [547, 215, 170, 170, 0.05]], cord: [535, 520, 75, 90] }, 1100, 619),
  office: s({ file: 'office', text: 'Out of office.', eyes: [625, 77, 690, 78], wind: [[690, 40, 44, 28, 1.6, 1, -0.2], [850, 430, 90, 90, 2.4, 1, 0.1], [470, 430, 70, 90, 2.4, -1, 0.1]], glow: [[310, 370, 80, 150, 0.35]], near: [[670, 300, 260, 300, 1]] }, 1100, 619),
  dayoff: { ...s({ file: 'dayoff', text: 'Took the day off.', eyes: [134, 272, 184, 272], wind: [[190, 238, 40, 22, 1.4, 1, -0.2], [60, 640, 60, 70, 2, -1, 0.1], [215, 640, 50, 70, 1.6, 1, 0.1]], glow: [[325, 312, 18, 30, 1]], near: [[150, 480, 150, 320, 1], [340, 420, 160, 360, 0.6]] }, 505, 900), w: 941, h: 1672 },
} satisfies Record<string, Scene>;
export type SceneName = keyof typeof scenes;

const VERT = `#version 300 es
in vec2 p; out vec2 v; void main(){ v = p; gl_Position = vec4(p * 2. - 1., 0, 1); }`;
const FRAG = `#version 300 es
precision highp float;
in vec2 v; out vec4 o;
uniform sampler2D pic; uniform float t, dawn, trail, storm, wild, lamp, tug, stars; uniform vec2 look, size, from, hold; uniform vec4 crop, eyes, net, cord;
uniform vec4 wa[4], wb[4], ga[3], na[3]; uniform vec2 gb[3]; uniform float nb[3]; uniform vec2 tr;
float hash(vec2 p){ p = fract(p * vec2(123.34, 456.21)); p += dot(p, p + 45.32); return fract(p.x * p.y); }
float noise(vec2 p){ vec2 i = floor(p), f = fract(p); f = f*f*(3.-2.*f); return mix(mix(hash(i), hash(i+vec2(1,0)), f.x), mix(hash(i+vec2(0,1)), hash(i+vec2(1,1)), f.x), f.y); }
float blob(vec2 q, vec4 b){ vec2 d = (q - b.xy) / b.zw; return exp(-dot(d, d) * 1.4); }
void main(){
  vec2 q = crop.xy + vec2(v.x, 1. - v.y) * crop.zw; vec2 a = vec2(size.x / size.y, 1.);
  // It is heavy, and it hangs on one hand.
  if (net.z > 0.) { vec2 d = (q - hold) * a; q += vec2(-d.y, d.x) * (sin(t * .9) * .012 + sin(t * 1.43 + 1.) * .005) * wild * blob(q, net * vec4(1., 1., 1.5, 1.5)) / a; }
  // The cord goes down when it is pulled, and so does the hand on it.
  if (cord.z > 0.) q.y -= tug * .017 * blob(q, cord);
  vec2 u = q;
  float near = 0.; for (int i = 0; i < 3; i++) near += blob(q, na[i]) * nb[i];
  u -= look * (.0035 + .0085 * min(near, 1.));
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
  // Somebody has switched off the Moon. What glows by itself goes on, and now one sees the stars, though none before the two or it.
  if (cord.z > 0.) {
    c *= mix(.05, 1., max(lamp, .85 * min(1., blob(q, ga[0] * vec4(1., 1., 1.7, 1.7)) * 1.6) * smoothstep(.22, .75, c)));
    if (stars > .002) {
      float sky = smoothstep(.03, .004, textureLod(pic, q, 5.).r) * smoothstep(.95, .7, q.y);
      for (int i = 0; i < 3; i++) {
        float n = i == 0 ? 6. : i == 1 ? 13. : 29.; vec2 g = q * a * n + float(i) * 7.3, id = floor(g); float big = hash(id + 31.3), d = length(fract(g) - .07 - .86 * vec2(hash(id + 7.), hash(id + 19.7))) / n * 1000.;
        float r = (i == 0 ? 2.1 : i == 1 ? 1.5 : 1.05) * (.7 + .5 * big);
        c += sky * stars * step(.35, hash(id + 53.9)) * (i == 0 ? 1. : i == 1 ? .75 : .34) * (.45 + .55 * big) * (.7 + .3 * sin(t * (1.1 + big * 2.3) + big * 40.)) * (exp(-d * d / (r * r)) + (i == 0 ? .1 * exp(-d * .32) : 0.));
      }
    }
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
  c = pow(max(c, 0.), .94) * 1.06; c += (hash(q * size + fract(t)) - .5) * .016 * lit;
  vec3 col = mix(vec3(0.), vec3(.945, .953, .965), c);
  // It is light, and what it falls on stays: so there is no edge and no box, whatever it lies on.
  float edge = smoothstep(0., .09, v.x) * smoothstep(1., .91, v.x) * smoothstep(0., .12, v.y) * smoothstep(1., .9, v.y);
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
  private lamp = new Spring(1, [26, 1]);
  private stars = new Spring(0, [1.5, 1]);
  private tug = new Spring(0, [60, 0.9]);
  private ready = false;
  private seen = true;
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
    for (const n of ['net', 'cord'] as const) gl.uniform4fv(u(n), scene[n] ?? [0, 0, 0, 0]);
    gl.uniform2f(u('size'), scene.w, scene.h);
    void load(scene.file).then((img) => {
      gl.bindTexture(gl.TEXTURE_2D, gl.createTexture());
      gl.texImage2D(gl.TEXTURE_2D, 0, gl.R8, gl.RED, gl.UNSIGNED_BYTE, img);
      gl.generateMipmap(gl.TEXTURE_2D);
      for (const [k, v] of [[gl.TEXTURE_MIN_FILTER, gl.LINEAR_MIPMAP_LINEAR], [gl.TEXTURE_MAG_FILTER, gl.LINEAR], [gl.TEXTURE_WRAP_S, gl.CLAMP_TO_EDGE], [gl.TEXTURE_WRAP_T, gl.CLAMP_TO_EDGE]] as const) gl.texParameteri(gl.TEXTURE_2D, k, v);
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
    const img = await load(this.scene.file);
    if (!on) return;
    const W = (this.el.width = Math.round(Math.min(1120, img.width * w)));
    const H = (this.el.height = Math.round((W * img.height * hh) / (img.width * w)));
    on.drawImage(img, x * img.width, y * img.height, w * img.width, hh * img.height, 0, 0, W, H);
    const all = on.getImageData(0, 0, W, H);
    const edge = (k: number, a: number, b: number) => Math.min(1, k / a, (1 - k) / b);
    for (let i = 0; i < all.data.length; i += 4) {
      const [px, py] = [((i / 4) % W) / W, Math.floor(i / 4 / W) / H];
      const light = all.data[i];
      all.data.set([241, 243, 246, light * edge(px, 0.09, 0.09) * edge(py, 0.12, 0.1)], i);
    }
    on.putImageData(all, 0, 0);
    this.el.classList.add('still');
    this.el.style.visibility = '';
  }
  private u: (n: string) => WebGLUniformLocation = () => 0 as never;
  private deaf = () => {};
  private see = (e: PointerEvent) => {
    const b = this.el.getBoundingClientRect();
    this.look[0].go(clamp((e.clientX - b.left - b.width / 2) / innerWidth, -1, 1) * 1.6);
    this.look[1].go(clamp((e.clientY - b.top - b.height / 2) / innerHeight, -1, 1) * 1.2);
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
  /** Somebody takes the cord of the lamp and draws it down, or lets go of it. */
  draws(down: boolean) {
    if (!calm()) this.tug.go(down ? 1 : 0, down ? [60, 0.9] : [26, 0.42]);
    this.start();
  }
  /** It is out, or on again. */
  switches() {
    const on = !this.lamp.to;
    this.lamp.go(on ? 1 : 0, on ? [34, 0.8] : [24, 1]);
    this.stars.go(on ? 0 : 1, on ? [14, 1] : [1.5, 1]);
    this.start();
  }
  end() {
    stop(this.step);
    this.deaf();
    this.gl?.getExtension('WEBGL_lose_context')?.loseContext();
    this.gl = null;
  }
  private step = (dt: number) => {
    if (!this.gl || !this.seen || !this.el.isConnected) return false;
    this.wild.step(dt);
    if (!calm()) this.t += dt * (1 + this.wild.x * 1.5);
    const all = [this.dawn, this.lamp, this.stars, this.tug, ...this.look];
    for (const s of all) s.step(dt);
    this.fit();
    this.draw();
    return !(calm() && all.every((s) => s.still(0.001)));
  };
  private draw() {
    const { gl, u } = this;
    if (!gl || !this.ready) return;
    gl.uniform1f(u('t'), this.t);
    gl.uniform1f(u('dawn'), this.dawn.x);
    gl.uniform1f(u('trail'), this.trail);
    gl.uniform1f(u('lamp'), this.lamp.x);
    gl.uniform1f(u('stars'), this.stars.x);
    gl.uniform1f(u('tug'), this.tug.x);
    gl.uniform1f(u('wild'), 1 + this.wild.x * 2.2);
    gl.uniform2f(u('look'), this.look[0].x, this.look[1].x);
    gl.drawArrays(gl.TRIANGLE_STRIP, 0, 4);
    // Before the first picture there is nothing, not a black box.
    if (this.el.style.visibility) this.el.style.visibility = '';
  }
}
