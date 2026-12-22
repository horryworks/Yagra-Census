// SPDX-License-Identifier: AGPL-3.0-only
// A settings page of several cards, each saved on its own, over one draft.

/** The draft after one card was saved: what that card sent is now what the server answered, and
 *  what the other cards hold unsaved stays. */
export function takeSaved<T extends object>(draft: T, saved: T, sent: object): T {
  const out = { ...draft };
  for (const key of Object.keys(sent) as (keyof T)[]) {
    if (key in saved) out[key] = saved[key];
  }
  return out;
}
