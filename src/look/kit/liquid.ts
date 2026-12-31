// The surfaces of the window. A page is a sheet with a flap, and the flap lies on what the page belongs to: the pane on
// the place that is open, the letter on its row. Both are one drop: where flap and sheet meet there is no corner, and
// when the flap moves on, it stretches. All of it is glass, and it lies on the lining of an envelope, which is made of
// the same V over and over. In the middle one doesn't see through; at its edge the glass bends what lies below it, and
// there it catches the light: that from above, and that of the pointer.

import { film } from './clock';

export interface Box { x: number; y: number; w: number; h: number; r: number }
/** `join`: how round the inner corners are where the boxes meet. `lift`: 0 lies flat, 1 is up in the air. */
/** `was`: the colour it comes from, and how far it has come. */
export interface Body { boxes: Box[]; join: number; fill: string; was?: [string, number]; lift?: number; alpha?: number; lining?: { kind: number; x: number; y: number; on: number } }

const BODIES = 7;
const BOXES = 8;
/** How far from its edge the glass is flat, and how much one sees through it before. */
const THICK = 15;
const SEEN = 2.6;
/** How far its shadow reaches. */
const FAR = 52;
const VERT = `#version 300 es
in vec2 a; void main() { gl_Position = vec4(a, 0., 1.); }`;
const FRAG = `#version 300 es
precision highp float;
uniform vec2 size; uniform float dpr; uniform int bodies; uniform vec4 shade; uniform vec4 rim; uniform vec4 night; uniform vec4 line; uniform vec3 lamp; uniform vec4 frame; uniform vec4 ring; uniform ivec3 kinds; uniform vec4 lin[${BODIES}];
uniform vec4 reach[${BODIES}]; uniform vec4 deep[${BODIES}];
uniform vec4 box[${BODIES * BOXES}]; uniform float rad[${BODIES * BOXES}]; uniform int many[${BODIES}]; uniform float joins[${BODIES}]; uniform vec4 fill[${BODIES}]; uniform float lifts[${BODIES}];
out vec4 o;
float rect(vec2 p, vec4 b, float r) { vec2 h = b.zw * .5; r = min(r, min(h.x, h.y)); vec2 q = abs(p - b.xy - h) - h + r; if (min(q.x, q.y) <= 0.) return max(q.x, q.y) - r; return pow(pow(q.x, 2.25) + pow(q.y, 2.25), 1. / 2.25) - r; }
vec2 way(vec2 p, vec4 b, float r) { vec2 h = b.zw * .5, c = p - b.xy - h; r = min(r, min(h.x, h.y)); vec2 q = abs(c) - h + r; return (q.x > 0. && q.y > 0. ? normalize(q) : q.x > q.y ? vec2(1., 0.) : vec2(0., 1.)) * sign(c); }
float both(float a, float b, float r) { vec2 u = max(vec2(r - a, r - b), vec2(0.)); return max(r, min(a, b)) - length(u); }
float body(int i, vec2 p) {
  if (many[i] == 1) return rect(p, box[i * ${BOXES}], rad[i * ${BOXES}]);
  float d = 1e4; vec2 g = vec2(0.);
  for (int j = 0; j < ${BOXES}; j++) {
    if (j >= many[i]) break;
    vec4 b = box[i * ${BOXES} + j];
    // So far away it has no part in what is here, nor in its shadow.
    vec2 off = max(b.xy - p, p - b.xy - b.zw);
    if (max(off.x, off.y) > ${FAR + 16}.) continue;
    float r = rad[i * ${BOXES} + j], e = rect(p, b, r); vec2 w = way(p, b, r);
    // Edges that go on in one line stay one line. Only where they meet at an angle it gets round.
    float k = joins[i] * clamp(1.15 - max(dot(g, w), 0.) * 1.15, 0., 1.);
    if (e < d) g = w;
    d = k < .01 ? min(d, e) : both(d, e, k);
  }
  return d;
}
float soft(float d, float s) { return .5 - .5 * tanh(clamp(1.15 * d / s, -6., 6.)); }
// The linings, the same as in lining.ts.
float ink(float d) { return smoothstep(.95, .15, d); }
float pat(int k, vec2 p) {
  if (k == 0) { float u = abs(fract(p.x / 22.) - .5) * 2.; return ink(abs(fract((p.y + u * 8.5) / 7.) - .5) * 5.5); }
  if (k == 1) { vec2 q = vec2(p.x + p.y, p.x - p.y) / 13.; vec2 f = abs(fract(q) - .5); vec2 e = fract(q) - .5; return max(ink(min(.5 - f.x, .5 - f.y) * 9.2), ink(length(e) * 9.2 - .5)); }
  if (k == 2) {
    float j = floor(p.y / 9.) + 1.; float r = 0.;
    for (int n = 0; n < 2; n++) { float off = mod(j, 2.) * 9.; vec2 c = vec2(mod(p.x + off + 9., 18.) - 9., p.y - j * 9.); r = length(c); if (r < 9.) break; j -= 1.; }
    return ink(min(abs(r - 8.6), abs(r - 4.8)));
  }
  if (k == 3) { vec2 g = floor(p / 9.); if (mod(g.x + g.y, 2.) > .5) return 0.; vec2 q = abs(fract(p / 9.) - .5) * 9.; return ink(max(min(q.x, q.y), max(q.x, q.y) - 2.700)); }
  vec2 g = floor(p / 14.); vec2 f = fract(p / 14.) * 14.; bool flat_ = mod(g.x + g.y, 2.) < .5; float v = flat_ ? f.y : f.x, w = flat_ ? f.x : f.y;
  return ink(max(abs(fract((v - 1.750) / 3.500) - .5) * 3.500, max(2. - w, w - 12.)));
}
/** What light falls on it. */
float shine(vec2 p) { vec2 to = p - lamp.xy; return lamp.z * exp(-dot(to, to) / 15000.); }
/** The lining everything lies on, with all the light that falls on it. */
float under(vec2 p) {
  float far = length(p - ring.xy) - ring.z, go = ring.w * exp(-far * far / 7000.);
  // Behind the front it is already the next one.
  int k = go > .12 ? kinds.z : far < 0. ? kinds.y : kinds.x;
  return pat(k, p) * (mix(.42, .1, smoothstep(0., 620., p.y)) + shine(p) + go * 3.4);
}
void main() {
  vec2 p = vec2(gl_FragCoord.x, size.y - gl_FragCoord.y) / dpr;
  // From the front to the back, and no further than one sees.
  vec3 c = vec3(0.); float left = 1.;
  for (int i = bodies - 1; i >= 0; i--) {
    float a = fill[i].a, l = max(lifts[i], 0.);
    if (a <= .001) continue;
    // Most points are far from every edge, and need not know how far.
    vec4 on = reach[i], in_ = deep[i];
    if (any(lessThan(p, on.xy)) || any(greaterThan(p, on.zw))) continue;
    float d = all(greaterThan(p, in_.xy)) && all(lessThan(p, in_.zw)) ? -99. : body(i, p);
    if (d > ${FAR}.) continue;
    float f = clamp(.5 - d * dpr, 0., 1.) * a;
    if (f > 0.) {
      vec3 rgb = fill[i].rgb;
      if (d > -${THICK + 1}.) {
        vec2 n = vec2(body(i, p + vec2(.5, 0.)) - body(i, p - vec2(.5, 0.)), body(i, p + vec2(0., .5)) - body(i, p - vec2(0., .5)));
        n /= max(length(n), .001);
        float near = clamp(1. + (d + .5) / 15., 0., 1.), up = max(-n.y, 0.);
        float edge = clamp(1.35 + d * dpr, 0., 1.);
        vec2 to = p - lamp.xy;
        // The edge of the glass is thick and round: what lies below it can be seen there, and it is bent.
        if (night.a > 0. && lifts[i] < 0.) { float b = clamp(1. + d / ${THICK}., 0., 1.); b *= b; rgb += line.rgb * line.a * under(p + n * b * 11.) * b * ${SEEN}; }
        rgb += rim.w * (edge * (rim.x * up * up + rim.y + rim.z * lamp.z * exp(-dot(to, to) / 13000.)) + rim.x * .16 * up * near * near * near * near);
      }
      // A letter lies on the lining of the account it came to.
      vec4 li = lin[i];
      if (li.y > 0.) { float down = p.y - li.w; if (down < 260.) rgb += rim.w * line.w * li.y * pat(int(li.x), p - li.zw) * (exp(-max(down, 0.) / 46.) * .75 + shine(p) * exp(-max(down, 0.) / 90.) * 1.3); }
      // What goes through the window shines through a little.
      if (night.a > 0. && ring.w > 0.) { float at = length(p - ring.xy) - ring.z; rgb += .045 * ring.w * exp(-at * at / 9000.); }
      c += left * f * rgb;
      left *= 1. - f;
    }
    if (left < .003) break;
    if (d > -1.5) {
      float s = shade.x * soft(d - .5, .55) + (lifts[i] < 0. ? 0. : shade.y * soft(body(i, p - vec2(0., 1. + l * 2.)), 1.6 + l * 3.) + shade.z * (.35 + .65 * l) * soft(body(i, p - vec2(0., 5. + 9. * l)), 13. + 16. * l));
      left *= 1. - clamp(s, 0., 1.) * min(a * 1.3, 1.);
    }
  }
  if (night.a > 0. && left > .003) {
    c += left * (night.rgb + line.rgb * line.a * under(p));
    left = 0.;
  }
  // Where nobody else draws the frame of the window, it ends here: with round corners, and a fine line around it.
  if (frame.x >= 0.) {
    float d = rect(p, vec4(0., 0., size / dpr), frame.x);
    // As large as the screen it has neither.
    if (frame.x > 0.) c = mix(c, vec3(frame.y), frame.z * clamp(dpr + .5 + d * dpr, 0., 1.));
    float a = clamp(.5 - d * dpr, 0., 1.);
    a *= frame.w;
    c *= a; left = 1. - a;
  }
  o = vec4(c, 1. - left);
}`;

/** The pointer is a light. Everything that is glass shines where it is near. */
export const lamp = { x: -999, y: -999, on: 0 };
/** Something goes through the window in a circle. In front of it is one lining, behind it the next, and in it one sees `of`. */
export const ring = { x: 0, y: 0, r: 0, on: 0, was: 0, next: 0, of: 0 };

/** A phone has colours of its own. */
const here = () => document.querySelector('.look') ?? document.documentElement;
export class Liquid {
  readonly el = document.createElement('canvas');
  private gl: WebGL2RenderingContext | null = null;
  private at: Record<string, WebGLUniformLocation | null> = {};
  /** All that the picture is made of, one after the other, and all that the last one was made of. */
  private now = new Float32Array(BODIES * (BOXES * 5 + 18) + 40);
  private was = new Float32Array(this.now.length).fill(NaN);
  private part = ((at) => (n: number) => this.now.subarray(at, (at += n)))(0);
  private box = this.part(BODIES * BOXES * 4);
  private rad = this.part(BODIES * BOXES);
  private joins = this.part(BODIES);
  private fill = this.part(BODIES * 4);
  private lifts = this.part(BODIES);
  private lin = this.part(BODIES * 4);
  private reach = this.part(BODIES * 4);
  private deep = this.part(BODIES * 4);
  private rest = this.part(40);
  private many = new Int32Array(BODIES);
  private colours = new Map<string, [number, number, number]>();
  private shade = [0, 0, 0, 0];
  private rim = [0, 0, 0, 1];
  private line = [0, 0, 0, 0];
  private frame = [1, 0];
  /** How round the corners of the window are, if they are drawn here. */
  round = -1;
  /** And how much of the window there is: one that has done what it was for fades out. */
  there = 1;
  private w = 0;
  private h = 0;
  private dpr = 1;

  /** `base`: it also draws what everything lies on. */
  constructor(private base = false) {
    this.el.className = 'liquid';
    // The graphics card may be taken away at any time, and some computers have none. Then the surfaces are plain ones.
    this.el.addEventListener('webglcontextlost', (e) => (e.preventDefault(), (this.gl = null), (this.el.style.visibility = 'hidden'), this.onlost()));
    this.el.addEventListener('webglcontextrestored', () => (this.build(), this.size(this.w, this.h), this.onlost()));
    this.build();
  }
  /** Everything has to be drawn anew. */
  onlost = () => {};
  /** Where there is no graphics card the processor would have to paint all of it: that takes far longer than a frame. */
  static slow = false;
  private build() {
    const gl = (this.gl = Liquid.slow ? null : this.el.getContext('webgl2', { alpha: true, premultipliedAlpha: true, antialias: false, powerPreference: 'high-performance', failIfMajorPerformanceCaveat: true }));
    if (!gl || gl.isContextLost()) return void ((this.gl = null), (this.el.style.visibility = 'hidden'));
    this.plain.replaceChildren();
    this.el.style.visibility = '';
    const prog = gl.createProgram()!;
    for (const [type, src] of [[gl.VERTEX_SHADER, VERT], [gl.FRAGMENT_SHADER, FRAG]] as const) {
      const s = gl.createShader(type)!;
      gl.shaderSource(s, src);
      gl.compileShader(s);
      if (!gl.getShaderParameter(s, gl.COMPILE_STATUS)) console.error(gl.getShaderInfoLog(s));
      gl.attachShader(prog, s);
    }
    gl.linkProgram(prog);
    gl.useProgram(prog);
    gl.bindBuffer(gl.ARRAY_BUFFER, gl.createBuffer());
    gl.bufferData(gl.ARRAY_BUFFER, new Float32Array([-1, -1, 3, -1, -1, 3]), gl.STATIC_DRAW);
    gl.enableVertexAttribArray(0);
    gl.vertexAttribPointer(gl.getAttribLocation(prog, 'a'), 2, gl.FLOAT, false, 0, 0);
    for (const n of ['size', 'dpr', 'bodies', 'shade', 'rim', 'night', 'line', 'lamp', 'frame', 'ring', 'kinds', 'lin', 'box', 'rad', 'many', 'joins', 'fill', 'lifts', 'reach', 'deep']) this.at[n] = gl.getUniformLocation(prog, n);
  }
  /** What there is instead when nothing can be painted: the same surfaces without what makes them glass. */
  readonly plain = Object.assign(document.createElement('div'), { className: 'plain' });
  private ground = document.createElement('s');
  private flat(bodies: Body[]) {
    const all = bodies.flatMap((b) => b.boxes.map((x, j) => ({ b, x, j })));
    // The lines behind an account are there, too: they say whose it is.
    if (this.base) {
      if (this.plain.firstChild !== this.ground) this.plain.prepend(this.ground);
      const says = `--l:var(--lining-${ring.next});opacity:${this.line[3] ? 1 : 0}`;
      if (this.ground.style.cssText !== says) this.ground.style.cssText = says;
    }
    const k = this.base ? 1 : 0;
    while (this.plain.children.length > all.length + k) this.plain.lastChild!.remove();
    all.forEach(({ b, x }, i) => {
      const s = ((this.plain.children[i + k] ?? this.plain.appendChild(document.createElement('i'))) as HTMLElement).style;
      s.cssText = `transform:translate3d(${x.x}px,${x.y}px,0);width:${Math.max(0, x.w)}px;height:${Math.max(0, x.h)}px;border-radius:${x.r}px;opacity:${b.alpha ?? 1};background:var(${b.fill})`;
    });
  }
  size(w: number, h: number) {
    this.dpr = devicePixelRatio || 1;
    this.w = w;
    this.h = h;
    this.el.width = Math.round(w * this.dpr);
    this.el.height = Math.round(h * this.dpr);
    this.el.style.width = `${w}px`;
    this.el.style.height = `${h}px`;
    this.gl?.viewport(0, 0, this.el.width, this.el.height);
    this.anew();
  }
  /** What was drawn is gone. */
  anew() {
    this.was.fill(NaN);
  }
  /** The colours and the shadows are those of the stylesheet. */
  theme() {
    this.colours.clear();
    const s = getComputedStyle(here());
    const all = (n: string) => s.getPropertyValue(n).split(' ').filter(Boolean).map(Number);
    this.shade = all('--shade');
    this.rim = all('--edge-light');
    this.line = all('--lining');
    this.frame = all('--frame');
    // Later on they would be asked for just as something opens.
    for (const v of ['--night', '--pane', '--env', '--card']) this.colour(v);
  }
  private colour(v: string) {
    let c = this.colours.get(v);
    if (!c) {
      // The build writes #ffffff as #fff.
      const x = getComputedStyle(here()).getPropertyValue(v).trim().replace(/^#(.)(.)(.)$/, '#$1$1$2$2$3$3');
      const n = parseInt(x.slice(1), 16);
      this.colours.set(v, (c = [(n >> 16) / 255, ((n >> 8) & 255) / 255, (n & 255) / 255]));
    }
    return c;
  }
  draw(bodies: Body[]) {
    if (!film.last) return;
    const { gl, at } = this;
    if (!gl) return this.flat(bodies);
    let i = 0;
    // What lies on top is more important than what is below it.
    for (const b of bodies.slice(-BODIES)) {
      const boxes = b.boxes.slice(0, BOXES);
      this.many[i] = boxes.length;
      this.joins[i] = b.join;
      this.lifts[i] = b.lift ?? 0;
      let c = this.colour(b.fill);
      if (b.was && b.was[1] < 1) {
        const a = this.colour(b.was[0]);
        c = c.map((x, j) => a[j] + (x - a[j]) * b.was![1]) as typeof c;
      }
      this.fill.set([c[0], c[1], c[2], b.alpha ?? 1], i * 4);
      this.lin.set(b.lining ? [b.lining.kind, b.lining.on, b.lining.x, b.lining.y] : [0, 0, 0, 0], i * 4);
      // What lies flat on the ground has no shadow but a fine line.
      const far = (b.lift ?? 0) < 0 ? 5 : FAR;
      const reach = [1e6, 1e6, -1e6, -1e6];
      let deep = [0, 0, 0, 0];
      boxes.forEach((x, j) => {
        const [w, h] = [Math.max(0, x.w), Math.max(0, x.h)];
        this.box.set([x.x, x.y, w, h], (i * BOXES + j) * 4);
        this.rad[i * BOXES + j] = x.r;
        reach[0] = Math.min(reach[0], x.x - far), reach[1] = Math.min(reach[1], x.y - far);
        reach[2] = Math.max(reach[2], x.x + w + far), reach[3] = Math.max(reach[3], x.y + h + far);
        // So far inside nothing is seen of the edge, not even in a corner.
        const k = Math.max(THICK + 1.5, (x.r * 0.37 + THICK + 1.5) / 1.36);
        if ((w - 2 * k) * (h - 2 * k) > (deep[2] - deep[0]) * (deep[3] - deep[1]) && w > 2 * k && h > 2 * k) deep = [x.x + k, x.y + k, x.x + w - k, x.y + h - k];
      });
      this.reach.set(reach, i * 4);
      this.deep.set(deep, i * 4);
      i++;
    }
    const n = this.colour('--night');
    this.rest.set([i, ...this.many, ...n, ...this.line, ...this.rim, ...this.shade, lamp.x, lamp.y, lamp.on, ring.x, ring.y, ring.r, ring.on, ring.was, ring.next, ring.of, this.round, ...this.frame, this.there]);
    // As long as nothing has changed, the picture there is stays.
    if (this.now.every((x, j) => x === this.was[j])) return;
    this.was.set(this.now);
    gl.uniform2f(at.size, this.el.width, this.el.height);
    gl.uniform1f(at.dpr, this.dpr);
    gl.uniform1i(at.bodies, i);
    gl.uniform4f(at.night, n[0], n[1], n[2], this.base ? 1 : 0);
    gl.uniform4fv(at.line, this.line);
    gl.uniform4fv(at.rim, this.rim);
    gl.uniform3f(at.lamp, lamp.x, lamp.y, lamp.on);
    gl.uniform4f(at.ring, ring.x, ring.y, ring.r, ring.on);
    gl.uniform4f(at.frame, this.round, this.frame[0], this.frame[1], this.there);
    gl.uniform3i(at.kinds, ring.was, ring.next, ring.of);
    gl.uniform4fv(at.lin, this.lin);
    gl.uniform4f(at.shade, this.shade[0], this.shade[1], this.shade[2], this.shade[3]);
    gl.uniform4fv(at.box, this.box);
    gl.uniform1fv(at.rad, this.rad);
    gl.uniform1iv(at.many, this.many);
    gl.uniform1fv(at.joins, this.joins);
    gl.uniform4fv(at.fill, this.fill);
    gl.uniform1fv(at.lifts, this.lifts);
    gl.uniform4fv(at.reach, this.reach);
    gl.uniform4fv(at.deep, this.deep);
    const t = this.seen < 5 ? performance.now() : 0;
    gl.drawArrays(gl.TRIANGLES, 0, 3);
    if (t) this.measures(gl, t);
  }
  private seen = 0;
  private best = 1e9;
  /** Not every browser says that there is no graphics card. Whoever reads a point of it has to wait until it is painted. */
  private measures(gl: WebGL2RenderingContext, t: number) {
    gl.readPixels(0, 0, 1, 1, gl.RGBA, gl.UNSIGNED_BYTE, new Uint8Array(4));
    // The first one also gets everything ready.
    if (this.seen++) this.best = Math.min(this.best, performance.now() - t);
    if (this.seen < 5 || this.best < 36) return;
    Liquid.slow = true;
    gl.getExtension('WEBGL_lose_context')?.loseContext();
  }
}
