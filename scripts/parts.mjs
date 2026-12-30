// Runs a test in several parts at once: most of its time it waits, for a page or for a server.
import { spawn } from 'node:child_process';
import { fileURLToPath } from 'node:url';

/**
 * Runs the script at `url` once for each of `parts`, up to `jobs` of them at once, and ends when all have. Each is
 * told in PART which one it is, and gets what `env` makes of its number (from 0), like a port of its own. What it
 * says is printed when it is done. A part that fails is run once more at the end, with nothing beside it, and only
 * counts if it fails again.
 */
export async function inParts(url, parts, jobs, env = () => ({})) {
  const waiting = parts.map((part, i) => ({ PART: String(part), ...env(i) }));
  let steps = 0;
  let failed = 0;
  const again = [];
  const one = async (own, last) => {
    const run = spawn(process.execPath, [fileURLToPath(url)], { env: { ...process.env, ...own }, stdio: ['ignore', 'pipe', 'inherit'] });
    let said = '';
    run.stdout.on('data', (text) => (said += text));
    const code = await new Promise((done) => run.on('close', done));
    process.stdout.write(code && !last ? said.replace(/^FAIL /gm, 'once more: ') : said);
    if (code && !last) return again.push(own);
    steps += said.split('\n').filter((line) => /^(ok  |FAIL) /.test(line)).length;
    if (code) failed++;
  };
  await Promise.all(Array.from({ length: Math.min(jobs, parts.length) }, async () => {
    for (let own = waiting.shift(); own; own = waiting.shift()) await one(own, jobs === 1);
  }));
  for (const own of again) await one(own, true);
  console.log(`\n${steps} steps in ${parts.length} parts${again.length ? `, ${again.length} of them run twice` : ''}${failed ? `, ${failed} failed` : ''}`);
  process.exit(failed ? 1 : 0);
}
