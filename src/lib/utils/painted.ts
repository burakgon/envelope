/** Runs once the browser has drawn what is there now; what it gives back calls that off. */
export function painted(run: () => void): () => void {
  let after = 0;
  const frame = requestAnimationFrame(() => (after = window.setTimeout(run)));
  return () => {
    cancelAnimationFrame(frame);
    clearTimeout(after);
  };
}
