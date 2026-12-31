// Long work done a little at a time, so that the window goes on meanwhile.
// With nobody to see it, it is done in one go: the system slows a hidden
// page's clock to a tick a second or fewer, and each wait would be that long.

const UNSEEN = globalThis.location && new URLSearchParams(location.search).has("unseen");
const alone = () => UNSEEN || document.hidden;

/** The window goes on between a piece of work and the next. Not a requestAnimationFrame: a covered window has none. */
export const breath = () => (alone() ? null : new Promise((next) => setTimeout(next)));

/** What draws @scene is ready. */
export const compiled = (renderer, scene, eye) => (alone() ? renderer.compile(scene, eye) : renderer.compileAsync(scene, eye));

/** The graphics card is through with all it has been told; or it has been waited for long enough: some never say so. */
export async function done(gl) {
  if (alone()) return;
  const s = gl.fenceSync(gl.SYNC_GPU_COMMANDS_COMPLETE, 0), until = performance.now() + 500;
  gl.flush();
  do await breath(); while (!alone() && gl.clientWaitSync(s, 0, 0) === gl.TIMEOUT_EXPIRED && performance.now() < until);
  gl.deleteSync(s);
}
