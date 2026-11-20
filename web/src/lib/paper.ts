/// The colours the page can be shown on. Only the screen changes: a PDF is
/// written on white paper whatever is chosen here, in the colours its export
/// dialog asks for.
export const PAPERS = ['neutral', 'warm', 'white'] as const;
export type Paper = (typeof PAPERS)[number];

const STORED = 'otofu.paper';

/// The paper this browser was last shown, or the default. A reading that fails
/// costs nothing but the choice.
export function recallPaper(): Paper {
  try {
    const kept = localStorage.getItem(STORED);
    if (PAPERS.includes(kept as Paper)) return kept as Paper;
  } catch {
    // Storage blocked: fall through to the default.
  }
  return 'neutral';
}

/// Shows the page on a paper and remembers it. The colour itself lives in the
/// tokens, keyed by the root's `data-paper`.
export function applyPaper(paper: Paper) {
  document.documentElement.dataset.paper = paper;
  try {
    localStorage.setItem(STORED, paper);
  } catch {
    // Nothing to do: the choice holds until the page is reloaded.
  }
}
