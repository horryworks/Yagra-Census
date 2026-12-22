// SPDX-License-Identifier: AGPL-3.0-only
// Copying to the clipboard, over plain HTTP too.

/** Copies `text`, which `shownIn` shows. A browser gives `navigator.clipboard` only to HTTPS and
 *  localhost; elsewhere the shown text is selected and copied from there, and stays selected, so
 *  that Ctrl+C still works when the browser refuses. */
export async function copyText(text: string, shownIn: Element | null): Promise<void> {
  if (navigator.clipboard) {
    try {
      await navigator.clipboard.writeText(text);
      return;
    } catch {
      // Refused: copy from the selection instead.
    }
  }
  const selection = window.getSelection();
  if (!shownIn || !selection) return;
  selection.selectAllChildren(shownIn);
  document.execCommand('copy');
}
