// Whether a popup or a dialog has the keyboard. Alt+letter opens a menu only
// when nothing like that is open: a popup's input and a dialog own their keys,
// and a menu opening behind them would take the focus away.

/** The page-covering parts of a popup (`popup-overlay`) and of a dialog (`ui-dialog-backdrop`). */
const OVERLAYS = ".popup-overlay, .ui-dialog-backdrop";

/** True while any popup or dialog is on the page. */
export function overlayOpen(root: ParentNode = document): boolean {
  return root.querySelector(OVERLAYS) !== null;
}
