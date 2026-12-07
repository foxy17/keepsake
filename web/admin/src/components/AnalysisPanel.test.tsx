import type { EventAdmin, FaceAnalysis, PhotoAnalysis } from '@photofinder/shared';
import { cleanup, fireEvent, render, screen, waitFor, within } from '@testing-library/preact';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { type AdminApi, ApiContext } from '../api';
import { mockAdminApi } from '../mock';
import { AnalysisPanel, takenLine } from './AnalysisPanel';

function face(partial: Partial<FaceAnalysis>): FaceAnalysis {
  return {
    face_id: 1,
    x: 0.1,
    y: 0.2,
    w: 0.2,
    h: 0.3,
    det_score: 0.9,
    analysed: true,
    rel_size: 1,
    main_subject: true,
    blur: 87.6,
    roll: 4.2,
    yaw: 0.05,
    pitch: 0.5,
    eyes: 'open',
    eye_ratio: 0.284,
    quality: 0.81,
    smile: 0.63,
    score: 0.77,
    ...partial,
  };
}

function analysis(partial: Partial<PhotoAnalysis>): PhotoAnalysis {
  return {
    photo_id: 11,
    rel_path: 'IMG_1010.jpg',
    analysed: true,
    graded: true,
    taken_at: 1_765_000_000,
    taken_exif: true,
    dhash: '00ff00ff00ff00ff',
    score: 0.74,
    hidden: false,
    faces: [],
    burst: [],
    ...partial,
  };
}

const TWO_FACES = [
  face({ face_id: 1, x: 0.1, y: 0.2, w: 0.2, h: 0.3 }),
  face({
    face_id: 2,
    x: 0.6,
    y: 0.25,
    w: 0.05,
    h: 0.08,
    rel_size: 0.18,
    main_subject: false,
    blur: 20.4,
    roll: -12.6,
    yaw: -0.31,
    eyes: 'unknown',
    eye_ratio: null,
    quality: null,
    smile: null,
    score: null,
  }),
];

const BURST = [
  { photo_id: 11, score: 0.74, best: true, hidden: false },
  { photo_id: 12, score: 0.61, best: false, hidden: false },
  { photo_id: 13, score: 0.32, best: false, hidden: true },
];

let event: EventAdmin;

async function show(byId: Record<number, PhotoAnalysis>, photoId = 11) {
  const base = mockAdminApi();
  event = await base.event(1);
  const api: AdminApi = mockAdminApi({
    photoAnalysis: async (_id, pid) => byId[pid],
  });
  const load = vi.spyOn(api, 'photoAnalysis');
  const onClose = vi.fn();
  render(
    <ApiContext.Provider value={api}>
      <AnalysisPanel event={event} photoId={photoId} onClose={onClose} />
    </ApiContext.Provider>,
  );
  await screen.findByTestId('analysis-preview');
  return { api, load, onClose };
}

const rowCells = (row: HTMLElement) => within(row).getAllByRole('cell').map((c) => c.textContent);

afterEach(() => {
  cleanup();
  vi.restoreAllMocks();
});

describe('analysis panel', () => {
  it('draws a box per face and marks background faces', async () => {
    await show({ 11: analysis({ faces: TWO_FACES }) });
    const boxes = screen.getAllByTestId('face-box');
    expect(boxes).toHaveLength(2);
    expect(boxes.map((b) => b.getAttribute('data-kind'))).toEqual(['main', 'background']);
    expect(boxes.map((b) => b.textContent)).toEqual(['1', '2']);
    expect(boxes[0].style.left).toBe('10%');
    expect(boxes[0].style.top).toBe('20%');
    expect(boxes[0].style.width).toBe('20%');
    expect(boxes[0].style.height).toBe('30%');
    expect(boxes[1].classList.contains('background')).toBe(true);

    const rows = screen.getAllByTestId('face-row');
    expect(rows).toHaveLength(2);
    expect(rowCells(rows[0])).toEqual(['1', 'Main', '100%', '88', 'Open', '0.28', '0.81', '63%', '4°', '0.05', '0.77']);
    expect(rowCells(rows[1])[0]).toBe('2');
    expect(rowCells(rows[1])[1]).toBe('Background');
    expect(rowCells(rows[1])[2]).toBe('18%');
    expect(rowCells(rows[1])[8]).toBe('-13°');
    expect(rowCells(rows[1])[9]).toBe('-0.31');
  });

  it("shows Can't tell for unknown eyes and not measured without the extra models", async () => {
    const ungraded = TWO_FACES.map((f) => ({ ...f, eyes: 'unknown' as const, eye_ratio: null, quality: null, smile: null }));
    await show({ 11: analysis({ graded: false, faces: ungraded }) });
    const cells = rowCells(screen.getAllByTestId('face-row')[0]);
    expect(cells[4]).toBe("Can't tell");
    expect(cells[5]).toBe('not measured');
    expect(cells[6]).toBe('not measured');
    expect(cells[7]).toBe('not measured');
    expect(screen.getByText('Eyes, quality and smile need the extra models (Settings).')).toBeTruthy();
  });

  it('marks the best and the hidden frames of the burst', async () => {
    await show({ 11: analysis({ faces: TWO_FACES, burst: BURST }) });
    const frames = screen.getAllByTestId('burst-frame');
    expect(frames).toHaveLength(3);
    expect(frames.map((f) => f.getAttribute('data-photo-id'))).toEqual(['11', '12', '13']);
    expect(frames[0].textContent).toContain('Best');
    expect(frames[0].textContent).toContain('0.74');
    expect(frames[0].getAttribute('aria-current')).toBe('true');
    expect(frames[1].textContent).not.toContain('Best');
    expect(frames[1].textContent).not.toContain('Hidden');
    expect(frames[1].textContent).toContain('0.61');
    expect(frames[2].textContent).toContain('Hidden');
    expect(frames[2].textContent).toContain('0.32');
    expect(screen.getByTestId('analysis-photo').textContent).toContain('Best of its burst');
    expect(screen.getByTestId('analysis-photo').textContent).not.toContain('Hidden as a bad shot');
  });

  it('clicking a burst frame loads its analysis', async () => {
    const third = analysis({ photo_id: 13, rel_path: 'IMG_1012.jpg', score: 0.32, hidden: true, faces: [TWO_FACES[0]], burst: BURST });
    const { load } = await show({ 11: analysis({ faces: TWO_FACES, burst: BURST }), 13: third });
    expect(screen.getAllByTestId('face-box')).toHaveLength(2);

    fireEvent.click(screen.getAllByTestId('burst-frame')[2]);
    await waitFor(() => expect(load).toHaveBeenLastCalledWith(1, 13));
    await waitFor(() => expect(screen.getAllByTestId('face-box')).toHaveLength(1));
    expect(screen.getByText('IMG_1012.jpg')).toBeTruthy();
    const line = screen.getByTestId('analysis-photo').textContent;
    expect(line).toContain('Hidden as a bad shot');
    expect(line).not.toContain('Best of its burst');
    expect(screen.getAllByTestId('burst-frame')[2].getAttribute('aria-current')).toBe('true');
  });

  it('keeps keyboard focus on the burst frame while the next photo loads', async () => {
    let release: () => void = () => {};
    const gate = new Promise<void>((r) => (release = r));
    const third = analysis({ photo_id: 13, rel_path: 'IMG_1012.jpg', faces: [TWO_FACES[0]], burst: BURST });
    const first = analysis({ faces: TWO_FACES, burst: BURST });
    const base = mockAdminApi();
    event = await base.event(1);
    const api: AdminApi = mockAdminApi({
      photoAnalysis: async (_id, pid) => {
        if (pid === 13) await gate;
        return pid === 13 ? third : first;
      },
    });
    render(
      <ApiContext.Provider value={api}>
        <AnalysisPanel event={event} photoId={11} onClose={() => {}} />
      </ApiContext.Provider>,
    );
    await screen.findByTestId('analysis-preview');
    const frame = screen.getAllByTestId('burst-frame')[2];
    frame.focus();
    fireEvent.click(frame);

    // While the next analysis is on its way the previous one stays, so the focused button stays too.
    await waitFor(() => expect(screen.getByTestId('analysis-panel').getAttribute('aria-busy')).toBe('true'));
    expect(screen.getAllByTestId('burst-frame')).toHaveLength(3);
    expect(document.activeElement).toBe(frame);

    release();
    await waitFor(() => expect(screen.getByText('IMG_1012.jpg')).toBeTruthy());
    const focused = document.activeElement as HTMLElement;
    expect(focused.getAttribute('data-testid')).toBe('burst-frame');
    expect(focused.getAttribute('data-photo-id')).toBe('13');
    expect(focused.getAttribute('aria-current')).toBe('true');
    expect(focused.closest('dialog')).toBeTruthy();
    expect(screen.getByTestId('analysis-panel').getAttribute('aria-busy')).toBeNull();
  });

  it('names a guest upload by its Guest uploads folder', async () => {
    await show({ 11: analysis({ rel_path: '.keepsake-uploads/7-Priya/12-IMG_5.jpg', faces: TWO_FACES }) });
    expect(screen.getByText('Guest uploads/7-Priya/12-IMG_5.jpg')).toBeTruthy();
    expect(screen.queryByText(/\.keepsake-uploads/)).toBeNull();
  });

  it('says when a photo has not been analysed', async () => {
    const raw = TWO_FACES.map((f) => ({ ...f, analysed: false, score: null }));
    await show({ 11: analysis({ analysed: false, graded: false, taken_at: null, taken_exif: false, dhash: null, score: null, faces: raw }) });
    expect(screen.getByText('This photo has not been analysed yet. Run Analyse photos in the Indexing tab.')).toBeTruthy();
    expect(screen.queryByText('Eyes, quality and smile need the extra models (Settings).')).toBeNull();
    expect(screen.queryByTestId('face-row')).toBeNull();
    // The faces found by indexing are still drawn.
    expect(screen.getAllByTestId('face-box')).toHaveLength(2);
  });

  it('closes', async () => {
    const { onClose } = await show({ 11: analysis({ faces: TWO_FACES }) });
    fireEvent.click(screen.getByRole('button', { name: 'Close' }));
    expect(onClose).toHaveBeenCalled();
  });
});

describe('capture time', () => {
  // Pinned to a zone away from UTC (and off the hour), so reading a camera time in local time,
  // or a file time in UTC, shows up as a different clock time.
  const savedTz = process.env.TZ;
  beforeEach(() => {
    process.env.TZ = 'Asia/Kolkata';
  });
  afterEach(() => {
    if (savedTz === undefined) delete process.env.TZ;
    else process.env.TZ = savedTz;
  });

  it('reads a camera time in UTC and a file time in local time', () => {
    // 2025-12-06 14:05:03 as written by the camera, stored as if it were UTC.
    const secs = Date.UTC(2025, 11, 6, 14, 5, 3) / 1000;
    // The zone really is in force (UTC+5:30).
    expect(new Date(secs * 1000).getHours()).toBe(19);

    const camera = takenLine(secs, true);
    expect(camera).toContain('14:05:03');
    expect(camera).not.toContain('19:35:03');
    expect(camera).toContain('from the camera');

    const file = takenLine(secs, false);
    expect(file).toContain('19:35:03');
    expect(file).not.toContain('14:05:03');
    expect(file).toContain('from the file date');
    expect(takenLine(null, false)).toBe('Capture time unknown');
  });
});
