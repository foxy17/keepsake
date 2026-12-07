import type { ExtrasStatus, GlobalSettings, ModelsStatus } from '@photofinder/shared';
import { cleanup, fireEvent, render, screen, waitFor } from '@testing-library/preact';
import { useState } from 'preact/hooks';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { ApiContext, type AdminApi } from '../api';
import { EXTRA_MODELS_BYTES, mockAdminApi } from '../mock';
import { ExtraModels } from './ExtraModels';

const SETTINGS: GlobalSettings = {
  port: 8080,
  data_dir: 'C:\\data',
  detector_model: 'scrfd_10g',
  index_threads: 4,
  use_directml: true,
  expose_admin: false,
  extra_models: false,
};

function withExtras(partial: Partial<ExtrasStatus>): () => Promise<ModelsStatus> {
  return async () => ({
    state: 'ready',
    files: [],
    provider: 'cpu',
    error: null,
    extras: { enabled: true, state: 'missing', files: [], total_bytes: EXTRA_MODELS_BYTES, error: null, ...partial },
  });
}

/** Renders the component under a parent that keeps the settings it reports, as the Settings screen does. */
function show(api: AdminApi, settings: GlobalSettings = SETTINGS) {
  const onChange = vi.fn();
  function Parent() {
    const [s, setS] = useState(settings);
    return (
      <ExtraModels
        settings={s}
        onChange={(next) => {
          onChange(next);
          setS(next);
        }}
      />
    );
  }
  render(
    <ApiContext.Provider value={api}>
      <Parent />
    </ApiContext.Provider>,
  );
  return onChange;
}

const toggle = () => screen.getByTestId('extra-models-toggle') as HTMLInputElement;
const status = () => screen.queryByTestId('extra-models-status');

afterEach(() => {
  cleanup();
  vi.restoreAllMocks();
});

describe('ExtraModels', () => {
  it('shows the size before it is on', async () => {
    show(mockAdminApi());
    expect(await screen.findByText('Finds closed eyes, soft faces and smiles so similar shots can be tidied. Downloads 28 MB once.')).toBeTruthy();
    expect(screen.getByText('Extra photo analysis')).toBeTruthy();
    expect(toggle().checked).toBe(false);
    await waitFor(() => expect(status()).toBeNull());
  });

  it('shows progress while downloading', async () => {
    const models = withExtras({
      state: 'downloading',
      files: [
        { name: '2d106det.onnx', done: 5_030_888, total: 5_030_888 },
        { name: 'ediffiqa_tiny_jun2024.onnx', done: 7_000_000, total: 7_272_678 },
      ],
    });
    show(mockAdminApi({ models }), { ...SETTINGS, extra_models: true });
    await waitFor(() => expect(status()?.textContent).toBe('Downloading… 12 of 28 MB'));
    expect(toggle().checked).toBe(true);
  });

  it('offers a retry after an error', async () => {
    const api = mockAdminApi({ models: withExtras({ state: 'error', error: 'network error: 2d106det.onnx: sha256 mismatch' }) });
    const patch = vi.spyOn(api, 'patchSettings');
    const onChange = show(api, { ...SETTINGS, extra_models: true });
    await waitFor(() => expect(status()?.textContent).toContain('network error: 2d106det.onnx: sha256 mismatch'));
    expect(status()?.textContent).toContain('The extra models could not be set up.');
    fireEvent.click(screen.getByTestId('extra-models-retry'));
    await waitFor(() => expect(patch).toHaveBeenCalledWith({ extra_models: true }));
    await waitFor(() => expect(onChange).toHaveBeenCalledWith(expect.objectContaining({ extra_models: true })));
  });

  it('offers a retry when it is on but nothing is loading', async () => {
    const api = mockAdminApi({ models: withExtras({ state: 'missing' }) });
    const patch = vi.spyOn(api, 'patchSettings');
    show(api, { ...SETTINGS, extra_models: true });
    await waitFor(() => expect(status()?.textContent).toBe('Extra photo analysis is on, but its models are not loaded.'));
    fireEvent.click(screen.getByTestId('extra-models-retry'));
    await waitFor(() => expect(patch).toHaveBeenCalledWith({ extra_models: true }));
  });

  it('tells the owner to analyse older photos when ready', async () => {
    show(mockAdminApi({ models: withExtras({ state: 'ready' }) }), { ...SETTINGS, extra_models: true });
    await waitFor(() => expect(status()?.textContent).toBe("On. Photos indexed earlier need Analyse photos on the event's Indexing tab."));
  });

  it('switches on and off through the settings', async () => {
    const api = mockAdminApi();
    const patch = vi.spyOn(api, 'patchSettings');
    const onChange = show(api);
    fireEvent.click(toggle());
    await waitFor(() => expect(patch).toHaveBeenCalledWith({ extra_models: true }));
    await waitFor(() => expect(onChange).toHaveBeenLastCalledWith(expect.objectContaining({ extra_models: true })));
    // The mock is ready at once.
    await waitFor(() => expect(status()?.textContent).toContain('On.'));
    expect(toggle().checked).toBe(true);
    fireEvent.click(toggle());
    await waitFor(() => expect(patch).toHaveBeenLastCalledWith({ extra_models: false }));
    await waitFor(() => expect(toggle().checked).toBe(false));
    await waitFor(() => expect(status()).toBeNull());
  });

  it('polls only while downloading or loading', async () => {
    vi.useFakeTimers({ shouldAdvanceTime: true });
    try {
      let calls = 0;
      const states: ExtrasStatus['state'][] = ['loading', 'loading', 'ready'];
      const api = mockAdminApi({
        models: async () => withExtras({ state: states[Math.min(calls++, states.length - 1)] })(),
      });
      show(api, { ...SETTINGS, extra_models: true });
      await waitFor(() => expect(status()?.textContent).toBe('Getting the extra models ready…'));
      await vi.advanceTimersByTimeAsync(2000);
      await vi.advanceTimersByTimeAsync(2000);
      await waitFor(() => expect(status()?.textContent).toContain('On.'));
      const after = calls;
      await vi.advanceTimersByTimeAsync(10_000);
      expect(calls).toBe(after);
      expect(after).toBe(3);
    } finally {
      vi.useRealTimers();
    }
  });
});
