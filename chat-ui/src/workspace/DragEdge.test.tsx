import { cleanup, fireEvent, render, screen } from "@testing-library/react";
import { useState } from "react";
import { afterEach, beforeAll, describe, expect, it } from "vitest";
import { DragEdge } from "./DragEdge";

// Giuseppe on 0.6.0-rc.1 (via 6c): the side panel could not be made wider. The edge's pointermove kept the
// onDrag of the press, whose width was the width at the press, while each move gives only its own step.
function Column() {
  const [width, setWidth] = useState(320);
  return (
    <div>
      <DragEdge side="left" label="Edge" onDrag={(d) => setWidth(width + d)} onReset={() => setWidth(320)} />
      <output>{width}</output>
    </div>
  );
}

describe("a dragged edge follows the whole drag", () => {
  afterEach(cleanup);
  beforeAll(() => {
    HTMLElement.prototype.setPointerCapture ??= () => {};
  });

  it("three moves of 40 px widen the column by 120 px", () => {
    render(<Column />);
    const edge = screen.getByRole("separator", { name: "Edge" });
    fireEvent.pointerDown(edge, { clientX: 1000, pointerId: 1 });
    for (const x of [960, 920, 880]) fireEvent.pointerMove(edge, { clientX: x, pointerId: 1 });
    fireEvent.pointerUp(edge, { pointerId: 1 });
    expect(screen.getByRole("status").textContent).toBe("440");
  });
});
