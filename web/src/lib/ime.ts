// SPDX-License-Identifier: AGPL-3.0-only
// Typing Japanese: while an input method is composing, Enter picks a candidate and Escape undoes the
// conversion. Neither is meant for the screen.

/** Whether this key press belongs to the input method. Safari ends the composition before it sends
 *  the key, and marks it with key code 229 alone. */
export function isComposing(e: { isComposing: boolean; keyCode: number }): boolean {
  return e.isComposing || e.keyCode === 229;
}
