/// How a print request ended: the browser's print dialog opened on the PDF,
/// the PDF opened in a new tab to be printed there, or that tab was blocked.
export type Printed = 'dialog' | 'tab' | 'blocked';

let frame: HTMLIFrameElement | null = null;
let url: string | null = null;

/// Prints a PDF through the browser's own viewer. The frame and its blob URL
/// live until the next print, since the print dialog reads them after this
/// returns.
export function printPdf(bytes: Uint8Array): Promise<Printed> {
  if (url) URL.revokeObjectURL(url);
  frame?.remove();

  const next = document.createElement('iframe');
  const source = URL.createObjectURL(new Blob([bytes.slice()], { type: 'application/pdf' }));
  frame = next;
  url = source;
  next.style.cssText =
    'position: fixed; right: 0; bottom: 0; width: 0; height: 0; border: 0; visibility: hidden';
  return new Promise((resolve) => {
    // Set before the frame is attached, so no `about:blank` load can print an
    // empty frame.
    next.onload = () => {
      try {
        next.contentWindow!.focus();
        next.contentWindow!.print();
        resolve('dialog');
      } catch {
        // Firefox's PDF viewer is cross-origin to the page, so the frame
        // cannot be printed from here.
        resolve(window.open(source, '_blank') ? 'tab' : 'blocked');
      }
    };
    next.src = source;
    document.body.appendChild(next);
  });
}
