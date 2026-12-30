/**
 * Has the icon in the tab go with the browser. The one in favicon.svg could tell light from dark by itself, but Safari
 * does not ask it, and others only once, while the page is loaded. Each has a file of its own, too, and the page names one.
 */
export function dressTab() {
  const light = matchMedia('(prefers-color-scheme: light)');
  const dress = () => {
    const icon = document.querySelector<HTMLLinkElement>('link[rel=icon]');
    if (icon) icon.href = new URL(`favicon-${light.matches ? 'day' : 'night'}.svg`, icon.href).href;
  };
  dress();
  light.addEventListener('change', dress);
}
