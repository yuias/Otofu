// Where the Export PDF dialog keeps what a user last chose — per browser, not
// in the document, the same as `midi.ts` and for the same reason: the options
// describe a print job, not the score.

const STORED = 'otofu.pdf';

/// What the dialog answers with, and what `Otofu.pdf` takes.
export type PdfChoice = { forScreen: boolean; bleedMm: number; cropMarks: boolean };

const DEFAULT_PDF: PdfChoice = { forScreen: false, bleedMm: 0, cropMarks: false };

/// A bleed in millimetres from what was typed: a finite number kept within
/// 0 to 10, so a typo cannot add a metre of paper, and 0 where it is not a
/// number. The native dialog reads its field by the same rule; the pattern
/// keeps to the decimal forms Rust's `f32` parsing takes, since `Number` alone
/// would also read "0x5" or "0b11".
export function bleedFrom(text: string): number {
  const trimmed = text.trim();
  const number = /^[+-]?(\d+\.?\d*|\.\d+)(e[+-]?\d+)?$/i.test(trimmed) ? Number(trimmed) : NaN;
  return Number.isFinite(number) ? Math.min(10, Math.max(0, number)) : 0;
}

/// The choice this browser last made, or the default. What storage holds is
/// outside data, so it is checked here and trusted after.
export function recallPdf(): PdfChoice {
  try {
    const kept = localStorage.getItem(STORED);
    if (kept) {
      const found = JSON.parse(kept);
      return {
        forScreen: found?.forScreen === true,
        bleedMm: bleedFrom(`${found?.bleedMm}`),
        cropMarks: found?.cropMarks === true,
      };
    }
  } catch {
    // Storage blocked or unreadable: fall through to the default.
  }
  return DEFAULT_PDF;
}

/// Remembers the choice, for next time the dialog opens.
export function keepPdf(chosen: PdfChoice) {
  try {
    localStorage.setItem(STORED, JSON.stringify(chosen));
  } catch {
    // Nothing to do: the choice holds until the page is reloaded.
  }
}
