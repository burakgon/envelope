// How large the window is. On Android the browser lays the whole page out anew each time somebody asks the window itself:
// whoever asks for every picture asks here.
export const win = { w: innerWidth, h: innerHeight };
const look = () => void ((win.w = innerWidth), (win.h = innerHeight));
// Before anybody else hears of it
addEventListener('resize', look, true);
window.visualViewport?.addEventListener('resize', look);
