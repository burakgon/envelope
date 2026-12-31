import { load } from './alive';
import { calm, run, stop } from './clock';
import { h } from './dom';
import { hears } from './ears';
import { Liquid } from './liquid';
import { Spring, clamp } from './spring';
import { win } from './win';

// The night is the back of an envelope, and the Moon is the seal that keeps it shut. One can take hold of the Moon: then the
// flap comes along, and what is in there is the day. The stars are the small holes in the paper.

/** How far down the flap reaches, and how large the Moon is, in heights of the picture. From when on it counts as shut. */
const [TIP, MOON, SHUT] = [0.455, 0.158, 0.03];
const VERT = `#version 300 es
in vec2 p; out vec2 v; void main(){ v = p; gl_Position = vec4(p * 2. - 1., 0, 1); }`;
const FRAG = `#version 300 es
precision highp float;
in vec2 v; out vec4 o;
uniform sampler2D moon, two, grain; uniform vec2 size, look; uniform float t, open, ring, dawn;
float g(vec2 p){ return texture(grain, p).r; }
/** The same without its corners, for what is large and soft. */
float soft(vec2 p){ vec2 i = floor(p), f = fract(p); return textureLod(grain, (i + f * f * (3. - 2. * f) + .5) / 256., 0.).r; }
float cloud(vec2 p){ return soft(p) * .5 + soft(p * 2.1 + 17.) * .27 + soft(p * 4.3 + 5.) * .15 + soft(p * 8.9 + 41.) * .08; }
/** The light on an edge as thin as one sees it. */
float line(float d, float w){ return exp(-d * d / (w * w)); }
void main(){
  float a = size.x / size.y, px = 1. / size.y, cx = a * .5;
  vec2 p = vec2(v.x * a, 1. - v.y);
  vec2 s = p - look * vec2(.010, .006), n = p + look * vec2(.012, .004);
  // The flap turns about its upper edge. What comes towards us gets larger.
  float th = open * 1.32, k = 1. / (1. - .24 * sin(th)), ty = ${TIP} * cos(th) * mix(1., k, .35);
  vec2 C = vec2(cx, ty); float R = ${MOON} * k;
  float hx = cx + .03, x = abs(s.x - cx) / hx;
  float yf = -.02 + (ty + .02) * (1. - x), f = (s.y - yf) / sqrt(1. + pow((ty + .02) / hx, 2.));
  float yi = -.02 + ${(TIP - 0.012).toFixed(3)} * (1. - x), in_ = (s.y - yi) / sqrt(1. + pow(${TIP} / hx, 2.));
  float yb = 1.03 - .60 * (1. - x), b = (s.y - yb) / sqrt(1. + pow(.6 / hx, 2.));
  // Paper: it is not quite even, and has a tooth one feels with the hand.
  float fib = cloud(s * vec2(5., 7.)) * .62 + soft(s * vec2(70., 150.)) * .22 + soft(s * vec2(260., 330.) + 9.) * .16;
  float tooth = soft(s * 420.) - .5;
  float d = length(s - C), L = 1. / (1. + pow(d / .235, 2.)), L2 = 1. / (1. + pow(d / .62, 2.));
  float paper = (.010 + .185 * L * (.55 + .45 * L) + .046 * L2 * L2) * (.66 + .68 * fib) + tooth * .030 * (.7 * L + .3 * L2 * L2);
  // The ring that runs through the paper when it is pressed shut.
  float wave = ring < 0. ? 0. : line(d - R - ring * 1.25, .045 + ring * .07) * exp(-ring * 2.3);
  // The pocket: two sides, and the lower flap over them.
  float over = smoothstep(-px, px, b);
  float c = paper * mix(.74, 1., over);
  c *= 1. - .55 * (1. - over) * exp(min(b, 0.) / .022);
  c += over * exp(-max(b, 0.) / .012) * .060 * L2 + line(b - .6 * px, .95 * px) * (.030 + .42 * L2 * L2 + wave * .8);
  // What is in there.
  float into = smoothstep(px, -px, in_);
  float turn = atan(s.x - cx, s.y + .22), rays = soft(vec2(turn * 13. + 40., t * .16)) * .6 + soft(vec2(turn * 31. + 90., 7. - t * .23)) * .4;
  float day = open * mix(1.04, .30, smoothstep(.10, 1.02, length((s - vec2(cx, .10)) * vec2(1., 1.25))));
  c = mix(c, day * (.86 + .22 * rays), into);
  c += line(in_, 1.3 * px) * .42 * open * L2 + (1. - into) * open * .46 * exp(-max(in_, 0.) / .16) * (.30 + .9 * rays * rays) * (.25 + .75 * L2);
  // The flap throws its shadow on what lies below it, wider the higher it is.
  float shade = exp(-max(f, 0.) / (.026 + .12 * open)); c *= 1. - .80 * shade * (1. - open * .75);
  float on = smoothstep(px, -px, f);
  c = mix(c, paper * 1.30 * (1. - .30 * open), on);
  c += on * exp(min(f, 0.) / .016) * .085 * L2 + line(f + .7 * px, 1.05 * px) * (.045 + .78 * L2 * L2 + wave) + on * open * .10 * exp(f / .05);
  c += wave * .15 * (.35 + fib);
  // Stars.
  for (int i = 0; i < 2; i++) {
    float z = i == 0 ? 11. : 19.; vec2 q = s * z + float(i) * 7.3, id = floor(q); vec4 r = texture(grain, (id + .5) / 256.);
    float r2 = texture(grain, (id.yx + 77.5) / 256.).r, r3 = texture(grain, (id + vec2(131.5, 57.5)) / 256.).r;
    float big = step(.80, r3); vec2 at = (id + .12 + .76 * vec2(r.r, r2) - float(i) * 7.3) / z;
    float tw = .72 + .28 * sin(t * (.6 + r2 * 1.3) + r.r * 40.);
    c += step(.52, r3) * exp(-pow(length(s - at) / (px * (.70 + big * .55)), 2.)) * (.10 + .34 * r2 + .40 * big) * tw * (1. - .9 * L) * (1. + 1.5 * open) * mix(1. - into, .55, on);
  }
  // The Moon.
  vec2 m = (s - C) / R; float md = length(m), disc = smoothstep(1. + 1.2 * px / R, 1. - 1.2 * px / R, md);
  float face = texture(moon, m * .486 + .5).r; face = (pow(face, 1.16) * 1.10 + .02) * (1. - .16 * pow(min(md, 1.), 6.));
  c += (1. - disc) * (.36 * exp(-max(md - 1., 0.) * 5.5) + .13 * exp(-max(md - 1., 0.) * 1.5));
  c = mix(c, face, disc);
  // Mist above the land.
  float mist = cloud(vec2(p.x * 1.7 - t * .022, p.y * 6.5 + t * .006)) * .6 + cloud(vec2(p.x * 3.1 + t * .035, p.y * 11.) + 60.) * .4;
  float low_ = smoothstep(.50, .84, p.y); c = mix(c, (.045 + .34 * L2 * L2 + .30 * open), smoothstep(.34, .74, mist) * low_ * .62);
  // The two.
  float hill = .855, tall = .345, wide = tall * 640. / 569.; vec2 at = vec2(cx - wide * .535, hill - tall + .008), uv = (n - at) / vec2(wide, tall);
  // It is looked at everywhere, or the borders would be wrong. Beside them there is nothing.
  {
    float there = step(.002, uv.x) * step(uv.x, .998) * step(.002, uv.y) * step(uv.y, .998);
    // Wind in the hair and in the coat, never in the other one.
    float gust = .6 + .4 * sin(t * .43) * sin(t * .27 + 2.);
    float hair = exp(-dot((uv - vec2(.335, .085)) / vec2(.075, .050), (uv - vec2(.335, .085)) / vec2(.075, .050))) * smoothstep(.26, .36, uv.x);
    float tail = smoothstep(.55, .95, uv.y) * smoothstep(.30, .02, uv.x) + smoothstep(.62, .92, uv.y) * smoothstep(.40, .56, uv.x) * smoothstep(.59, .55, uv.x);
    float sway = sin(uv.y * 9. - t * 2.1 + uv.x * 14.) + .5 * sin(uv.y * 17. - t * 3.7);
    vec2 u = uv + vec2(sway * .0085, sway * .0035) * tail * gust + vec2(sin(uv.x * 60. - t * 4.6) * .0016, sin(uv.x * 46. - t * 5.2) * .0050) * hair * gust;
    vec4 b2 = texture(two, u) * there; float A = b2.a, lum = b2.r;
    // The line of light in the one face looks at whoever is looking, and the strands in the other one's beard glow.
    vec2 eye = (uv - vec2(.3095, .1310)) * vec2(wide, tall); float e = exp(-pow(eye.y / (.62 * px + .0003), 2.)) * smoothstep(.0118, .0085, abs(eye.x)) * (.30 + 1.1 * exp(-pow((eye.x - look.x * .009) / .0032, 2.)));
    float lid = smoothstep(.0, .012, abs(fract(t / 6.7) - .5));
    float beard = exp(-pow(length((uv - vec2(.765, .185)) / vec2(.030, .055)), 2.)) * (.75 + .5 * sin(t * 1.35) * sin(t * .83));
    c = c * (1. - A) + lum * (1.12 + .35 * open + beard * 1.7) + e * .8 * lid * A;
  }
  // The hill, and the grass on it.
  float bend = sin(t * .9 + n.x * 5.) * .6 + sin(t * 1.7 + n.x * 11.) * .4;
  float blade = g(vec2(n.x * 1.35 + bend * .0006, .37)) * .35 + g(vec2(n.x * 4.1 + bend * .0010, .71)) * .65;
  float dome = hill + .125 * pow(abs(n.x - cx) / .9, 2.), top = dome - .020 * blade - .004 * g(vec2(n.x * .4, .9));
  float ground = smoothstep(top - px, top + px * 1.5, n.y), under = max(n.y - top, 0.);
  float Lg = 1. / (1. + pow((n.x - cx) / .42, 2.));
  float grass = exp(-under / .010) * (.20 + 1.0 * pow(g(vec2(n.x * 5.2 + bend * .0010, n.y * .55)), 2.)) + .16 * exp(-under / .05) * g(vec2(n.x * 5.2, n.y * 1.3));
  c = mix(c, grass * Lg * (.62 + .75 * open), ground);
  // It begins at the Moon.
  float lit = smoothstep(d * .75 - .02, d * .75 + .40, dawn * 1.7); c *= lit;
  c = max(c, 0.); c = c / (1. + max(c - .82, 0.) * .9);
  c += (fract(sin(dot(gl_FragCoord.xy + fract(t), vec2(12.9898, 78.233))) * 43758.5453) - .5) * .012 * lit;
  vec3 col = vec3(.945, .953, .965) * c;
  // The night is black, and further down it is over.
  float night = smoothstep(1., .84, p.y);
  o = vec4(col, max(max(col.r, max(col.g, col.b)), .93)) * night;
}`;

/** Where the Moon is, for how far it is open, and the other way round: it stays below the finger. */
const lies = (open: number) => TIP * Math.cos(open * 1.32) * (0.65 + 0.35 / (1 - 0.24 * Math.sin(open * 1.32)));
const opens = (y: number) => {
  if (y >= TIP) return Math.max((TIP - y) * 0.5, -0.06);
  let [a, b] = [0, 1.03];
  for (let i = 0; i < 16; i++) lies((a + b) / 2) > y ? (a = (a + b) / 2) : (b = (a + b) / 2);
  return a;
};
export class Sky {
  readonly el: HTMLCanvasElement;
  /** 0: night, and the envelope is shut. 1: it is open. */
  readonly open = new Spring(1, [15, 0.86]);
  readonly dawn = new Spring(0, [4.5, 1]);
  private gl: WebGL2RenderingContext | null;
  private look = [new Spring(0, [4, 1]), new Spring(0, [4, 1])];
  private names = new Map<string, WebGLUniformLocation | null>();
  private t = 40;
  private ring = -1;
  private wanted = 0;
  private ready = false;
  private seen = true;
  private held: { y: number; from: number; moved: boolean } | null = null;
  private deaf = () => {};
  constructor(says: string) {
    this.el = h<HTMLCanvasElement>('canvas.sealed', { role: 'img', 'aria-label': says, style: { visibility: 'hidden' } });
    const gl = (this.gl = Liquid.slow ? null : this.el.getContext('webgl2', { alpha: true, premultipliedAlpha: true, antialias: false, preserveDrawingBuffer: false, powerPreference: 'high-performance', failIfMajorPerformanceCaveat: true }));
    if (!gl) {
      void this.still();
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
    this.paper(gl);
    void Promise.all(['moon', 'two'].map((file) => load(file))).then(([moon, two]) => {
      if (!this.gl) return;
      this.put(1, 'moon', moon, false);
      this.put(2, 'two', two, true);
      this.ready = true;
      this.open.go(0, [10, 0.9]);
      this.dawn.jump(calm() ? 1 : 0.4).go(1);
      this.start();
    });
    new ResizeObserver(() => this.fit()).observe(this.el);
    new IntersectionObserver((e) => ((this.seen = e.at(-1)!.isIntersecting), this.seen && this.start())).observe(this.el);
    this.deaf = hears('pointermove', this.see);
    this.el.addEventListener('mousedown', this.take);
  }
  private u(n: string) {
    if (!this.names.has(n)) this.names.set(n, this.gl!.getUniformLocation(this.gl!.getParameter(this.gl!.CURRENT_PROGRAM) as WebGLProgram, n));
    return this.names.get(n)!;
  }
  private put(unit: number, name: string, img: TexImageSource, premultiply: boolean) {
    const gl = this.gl!;
    gl.activeTexture(gl.TEXTURE0 + unit);
    gl.bindTexture(gl.TEXTURE_2D, gl.createTexture());
    gl.pixelStorei(gl.UNPACK_PREMULTIPLY_ALPHA_WEBGL, premultiply);
    gl.texImage2D(gl.TEXTURE_2D, 0, gl.RGBA, gl.RGBA, gl.UNSIGNED_BYTE, img);
    gl.generateMipmap(gl.TEXTURE_2D);
    for (const [k, v] of [[gl.TEXTURE_MIN_FILTER, gl.LINEAR_MIPMAP_LINEAR], [gl.TEXTURE_MAG_FILTER, gl.LINEAR], [gl.TEXTURE_WRAP_S, gl.CLAMP_TO_EDGE], [gl.TEXTURE_WRAP_T, gl.CLAMP_TO_EDGE]] as const) gl.texParameteri(gl.TEXTURE_2D, k, v);
    gl.uniform1i(this.u(name), unit);
  }
  /** What makes paper out of an even grey. The same every time. */
  private paper(gl: WebGL2RenderingContext) {
    const bits = new Uint8Array(256 * 256);
    for (let i = 0, s = 7; i < bits.length; i++) bits[i] = (s = (s * 1103515245 + 12345) & 0x7fffffff) >> 16;
    gl.activeTexture(gl.TEXTURE0);
    gl.bindTexture(gl.TEXTURE_2D, gl.createTexture());
    gl.texImage2D(gl.TEXTURE_2D, 0, gl.R8, 256, 256, 0, gl.RED, gl.UNSIGNED_BYTE, bits);
    gl.generateMipmap(gl.TEXTURE_2D);
    for (const [k, v] of [[gl.TEXTURE_MIN_FILTER, gl.LINEAR_MIPMAP_LINEAR], [gl.TEXTURE_MAG_FILTER, gl.LINEAR], [gl.TEXTURE_WRAP_S, gl.REPEAT], [gl.TEXTURE_WRAP_T, gl.REPEAT]] as const) gl.texParameteri(gl.TEXTURE_2D, k, v);
    gl.uniform1i(this.u('grain'), 0);
  }
  /** Without a graphics card it is a picture. */
  private async still() {
    const on = this.el.getContext('2d');
    const img = await load('about');
    if (!on) return;
    [this.el.width, this.el.height] = [img.width, img.height];
    on.drawImage(img, 0, 0);
    this.el.classList.add('still');
    this.el.style.visibility = '';
  }
  private see = (e: PointerEvent) => {
    const b = this.el.getBoundingClientRect();
    this.look[0].go(clamp((e.clientX - b.left - b.width / 2) / win.w, -1, 1) * 1.6);
    this.look[1].go(clamp((e.clientY - b.top - b.height / 2) / win.h, -1, 1) * 1.2);
    if (!this.held) return void (this.el.style.cursor = this.over(e.clientX, e.clientY) ? 'grab' : '');
    // What moves below the pointer makes the browser say that it moved, and then no button is down.
    if (!e.buttons && (e.movementX || e.movementY)) return this.drop();
    if (!e.buttons) return;
    const by = (e.clientY - this.held.y) / b.height;
    if (Math.abs(by) > 0.012) this.held.moved = true;
    this.open.go(opens(this.held.from + by), [34, 0.9]);
    this.start();
  };
  private over(x: number, y: number) {
    const b = this.el.getBoundingClientRect();
    const [dx, dy] = [(x - b.left - b.width / 2) / b.height, (y - b.top) / b.height - lies(this.open.x)];
    return Math.hypot(dx, dy) < MOON * 1.15;
  }
  private take = (e: MouseEvent) => {
    if (e.button || !this.over(e.clientX, e.clientY)) return;
    e.preventDefault();
    this.held = { y: e.clientY, from: lies(this.open.x), moved: false };
    this.el.style.cursor = 'grabbing';
    addEventListener('mouseup', this.drop, { once: true });
  };
  /** It shuts by itself. Whoever has only pressed sees it open first. */
  private drop = () => {
    const was = this.held;
    this.held = null;
    if (!was) return;
    this.el.style.cursor = '';
    if (was.moved) this.open.go(0, [15, 0.86]);
    else this.open.go(1, [9, 1]), (this.wanted = 1.5);
    this.start();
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
  end() {
    stop(this.step);
    this.deaf();
    this.gl?.getExtension('WEBGL_lose_context')?.loseContext();
    this.gl = null;
  }
  private step = (dt: number) => {
    if (!this.gl || !this.seen || !this.el.isConnected) return false;
    if (!calm()) this.t += dt;
    if (this.wanted > 0 && (this.wanted -= dt) <= 0) this.open.go(0, [15, 0.86]);
    const was = this.open.x;
    this.open.step(dt);
    this.dawn.step(dt);
    // Shut: the seal is on.
    if (was > SHUT && this.open.x <= SHUT && !this.held) this.ring = 0;
    else if (this.ring >= 0 && (this.ring += dt) > 2.4) this.ring = -1;
    for (const s of this.look) s.step(dt);
    this.fit();
    this.draw();
    return !(calm() && this.dawn.still(0.001) && this.open.still(0.001) && this.ring < 0 && this.look.every((s) => s.still(0.001)));
  };
  private draw() {
    const { gl } = this;
    if (!gl || !this.ready) return;
    gl.uniform2f(this.u('size'), this.el.width, this.el.height);
    gl.uniform2f(this.u('look'), this.look[0].x, this.look[1].x);
    gl.uniform1f(this.u('t'), this.t);
    gl.uniform1f(this.u('open'), Math.max(this.open.x, -0.05));
    gl.uniform1f(this.u('ring'), this.ring);
    gl.uniform1f(this.u('dawn'), this.dawn.x);
    gl.drawArrays(gl.TRIANGLE_STRIP, 0, 4);
    if (this.el.style.visibility) this.el.style.visibility = '';
  }
}
