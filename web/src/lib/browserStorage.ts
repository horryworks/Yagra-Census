// SPDX-License-Identifier: AGPL-3.0-only
// This browser's storage, or nothing. A browser told to block site data throws on the mere mention of
// `window.localStorage`, so no module may touch it directly: the WebUI would not even start.

/** `window.localStorage`, or undefined when there is no window or the browser refuses it. */
export function localStore(): Storage | undefined {
  try {
    return typeof window === 'undefined' ? undefined : window.localStorage;
  } catch {
    return undefined;
  }
}
