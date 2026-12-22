// SPDX-License-Identifier: AGPL-3.0-only
import { afterEach, describe, expect, it, vi } from 'vitest';
import { copyText } from './clipboard';

afterEach(() => {
  vi.unstubAllGlobals();
});

describe('copyText', () => {
  const shown = {} as Element;
  const page = () => {
    const selectAllChildren = vi.fn();
    const execCommand = vi.fn(() => true);
    vi.stubGlobal('window', { getSelection: () => ({ selectAllChildren }) });
    vi.stubGlobal('document', { execCommand });
    return { selectAllChildren, execCommand };
  };

  it('uses the clipboard where the browser gives it', async () => {
    const writeText = vi.fn(async () => {});
    vi.stubGlobal('navigator', { clipboard: { writeText } });
    const { execCommand } = page();
    await copyText('cen_example', shown);
    expect(writeText).toHaveBeenCalledWith('cen_example');
    expect(execCommand).not.toHaveBeenCalled();
  });

  it('copies the shown text over plain HTTP, where there is no clipboard', async () => {
    vi.stubGlobal('navigator', {});
    const { selectAllChildren, execCommand } = page();
    await copyText('cen_example', shown);
    expect(selectAllChildren).toHaveBeenCalledWith(shown);
    expect(execCommand).toHaveBeenCalledWith('copy');
  });
});
