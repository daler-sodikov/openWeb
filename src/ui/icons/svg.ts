/** Turns the markup of an SVG file into an element (an `<svg>` of class `ui-icon`). */
export function parseSvg(markup: string, extraClass = ""): SVGElement {
  const doc = new DOMParser().parseFromString(markup, "image/svg+xml");
  const svg = doc.documentElement;
  if (svg.localName !== "svg" || doc.querySelector("parsererror")) {
    throw new Error("not a valid SVG icon");
  }
  const node = document.importNode(svg, true) as unknown as SVGElement;
  node.setAttribute("class", `ui-icon ${extraClass}`.trim());
  node.setAttribute("aria-hidden", "true");
  node.setAttribute("focusable", "false");
  // The icon's size comes from `.ui-icon`, not from the file's attributes.
  node.removeAttribute("width");
  node.removeAttribute("height");
  return node;
}
