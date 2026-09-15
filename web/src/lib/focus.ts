/// Handed to a menu's or dialog's `onCloseAutoFocus` so that closing it leaves
/// nothing in the chrome focused.
///
/// bits-ui gives focus back to whatever opened the popup, which keeps a
/// menubar trigger highlighted after its menu is gone. Declining that lets
/// focus fall to the body as the popup leaves the DOM, and the window hears
/// keys from there. Nothing is blurred here: a menu item that opens a dialog
/// closes its menu after the dialog has already taken focus.
export function focusPage(event: Event) {
  event.preventDefault();
}
