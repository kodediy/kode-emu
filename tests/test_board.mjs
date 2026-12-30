// ui/pane.js in node: the shapes of a board's copper. node --test tests/test_board.mjs
import { test } from "node:test";
import assert from "node:assert/strict";
import { arc, around } from "../ui/pane.js";

const flags = (d) => d.match(/A\S+ \S+ 0 (\d) (\d)/).slice(1).join("");

test("an arc goes through its middle", () => {
  // An svg's y goes down: from the right, by the bottom, to the left is clockwise.
  assert.equal(flags(arc([[1, 0], [0, 1], [-1, 0.001]])), "01");
  assert.equal(flags(arc([[1, 0], [0, -1], [-1, 0.001]])), "10");
  assert.equal(flags(arc([[1, 0], [0.7071, 0.7071], [0, 1]])), "01");
  // The same ends the long way round, three quarters of the circle.
  assert.equal(flags(arc([[1, 0], [-0.7071, -0.7071], [0, 1]])), "10");
  assert.equal(arc([[0, 0], [1, 1], [2, 2]]), "M0 0L2 2");
});

test("what is on a board has a box, and nothing has none", () => {
  assert.deepEqual(around([[1, 2], [4, 1], [3, 7]]), [1, 1, 3, 6]);
  assert.equal(around([]), null);
});
