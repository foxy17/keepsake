import type { LogEntry, LogKind } from '@photofinder/shared';
import { describe, expect, it } from 'vitest';
import { describeEntry } from './logEntry';

const entry = (kind: LogKind, detail: LogEntry['detail']): LogEntry => ({
  id: 1,
  ts: 0,
  event_id: 1,
  event_name: 'Alpha',
  guest_id: 1,
  guest_name: 'Ann',
  phone: null,
  email: null,
  kind,
  detail,
  ip: null,
  country: null,
  device: 'iPhone',
});

describe('describeEntry', () => {
  it('names the photo in new view and download rows', () => {
    expect(describeEntry(entry('view', { photo_id: 12, name: 'IMG_4103.HEIC' }))).toBe('Viewed IMG_4103.HEIC');
    expect(describeEntry(entry('download', { photo_id: 12, mode: 'originals', name: 'IMG_4103.jpg' }))).toBe(
      'Downloaded IMG_4103.jpg',
    );
    expect(describeEntry(entry('download', { photo_id: 12, mode: 'previews', name: 'IMG_4103.jpg' }))).toBe(
      'Downloaded IMG_4103.jpg (smaller copy)',
    );
  });

  it('falls back to the id for older rows', () => {
    expect(describeEntry(entry('view', { photo_id: 12 }))).toBe('Viewed photo #12');
    expect(describeEntry(entry('download', { photo_id: 12, mode: 'originals' }))).toBe('Downloaded photo #12');
    expect(describeEntry(entry('view', {}))).toBe('Viewed a photo');
    expect(describeEntry(entry('download', { name: '' }))).toBe('Downloaded a photo');
  });

  it('says which way a guest came in', () => {
    expect(describeEntry(entry('enter', {}))).toBe('Entered the event');
    expect(describeEntry(entry('enter', { link_id: 4 }))).toBe('Entered through a personal or family link');
    expect(describeEntry(entry('enter', { folder_id: 2, folder: 'Portraits' }))).toBe('Opened the folder Portraits');
  });

  it('describes an upload', () => {
    expect(describeEntry(entry('upload', { upload_id: 3, name: 'IMG_1.jpg', bytes: 2_400_000 }))).toBe('Added a photo: IMG_1.jpg');
    expect(describeEntry(entry('upload', {}))).toBe('Added a photo');
  });
});
