// What laying a table leaves behind, hundreds of MB of models already read and
// of the page before this one, stays there until the browser needs the room.
// The app can ask it to clean up now (app/src/mac.rs): that stops the page for
// an instant, so it waits until nothing moves.

/** How long nothing has to have moved, and the most that is waited for it, in ms. */
const QUIET = 1500, MOST = 30000;
let asked = 0;

/** Has the browser cleaned up, once nothing has moved on @stage for a while. */
export function tidy(stage) {
  if (!window.inApp) return;
  const from = performance.now();
  let drawn = stage.shared.drawn, since = from;
  clearInterval(asked);
  asked = setInterval(() => {
    const now = performance.now();
    // With nothing moving, one a second is drawn all the same.
    if (stage.shared.drawn - drawn > 2) since = now;
    drawn = stage.shared.drawn;
    if (now - since < QUIET && now - from < MOST) return;
    clearInterval(asked);
    location.href = "kode-emu://tidy";
  }, 500);
}
