// What a picture is drawn on before it is in the window. A canvas that smooths
// its own edges takes four points of each pixel, colour and depth: 127 MB in a
// window of 1280 × 788, on a Mac's screen. There a pixel is half of what it was,
// and two do: it is drawn here, and handed over to a canvas that has neither.

/** What @renderer draws in its canvas goes to a picture of its own; the
 *  function that is given back puts it in the canvas. */
export function screen(renderer) {
  const gl = renderer.getContext(), whole = gl.createFramebuffer(), colour = gl.createRenderbuffer(), depth = gl.createRenderbuffer();
  const points = Math.min(renderer.getPixelRatio() < 2 ? 4 : 2, gl.getParameter(gl.MAX_SAMPLES));
  // For three.js it is the canvas: "none" is this one, and what a canvas calls its back is this one's colour.
  const { bindFramebuffer, drawBuffers } = gl, bind = bindFramebuffer.bind(gl);
  gl.bindFramebuffer = (to, which) => bind(to, which ?? whole);
  gl.drawBuffers = (which) => drawBuffers.call(gl, which[0] === gl.BACK ? [gl.COLOR_ATTACHMENT0] : which);
  let w = 0, h = 0;
  const fit = () => {
    if (w === gl.drawingBufferWidth && h === gl.drawingBufferHeight) return;
    w = gl.drawingBufferWidth; h = gl.drawingBufferHeight;
    for (const [is, of] of [[colour, gl.RGBA8], [depth, gl.DEPTH_COMPONENT24]]) {
      gl.bindRenderbuffer(gl.RENDERBUFFER, is);
      gl.renderbufferStorageMultisample(gl.RENDERBUFFER, points, of, w, h);
    }
    gl.bindRenderbuffer(gl.RENDERBUFFER, null);
  };
  fit();
  bind(gl.FRAMEBUFFER, whole);
  gl.framebufferRenderbuffer(gl.FRAMEBUFFER, gl.COLOR_ATTACHMENT0, gl.RENDERBUFFER, colour);
  gl.framebufferRenderbuffer(gl.FRAMEBUFFER, gl.DEPTH_ATTACHMENT, gl.RENDERBUFFER, depth);
  const setSize = renderer.setSize.bind(renderer);
  renderer.setSize = (...size) => { setSize(...size); fit(); };
  return () => {
    bind(gl.READ_FRAMEBUFFER, whole);
    bind(gl.DRAW_FRAMEBUFFER, null);
    gl.blitFramebuffer(0, 0, w, h, 0, 0, w, h, gl.COLOR_BUFFER_BIT, gl.NEAREST);
    gl.invalidateFramebuffer(gl.READ_FRAMEBUFFER, [gl.COLOR_ATTACHMENT0, gl.DEPTH_ATTACHMENT]);
    bind(gl.FRAMEBUFFER, whole);
  };
}
