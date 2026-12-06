import type { SelfieFailure } from '@photofinder/shared';
import { useEffect, useRef, useState } from 'preact/hooks';
import { ApiError, RETAKE, errorMessage, isTransient, type GuestApi } from '../api';
import type { SessionErrorHandler } from '../app';
import { fileToJpeg, videoFrameToJpeg } from '../lib/selfie';

export const POLL_MS = 1000;
/** Longest wait between polls after failures (doubling from POLL_MS). */
export const POLL_BACKOFF_MAX_MS = 8000;
/** How long polls may keep failing (a dropped connection, a busy tunnel) before giving up. */
export const POLL_GIVE_UP_MS = 60_000;

/** Wait before the next poll after `misses` failures in a row; a Retry-After header wins. */
export function pollDelay(misses: number, e?: unknown): number {
  if (misses === 0) return POLL_MS;
  if (e instanceof ApiError && e.retryAfterSecs != null) return Math.min(e.retryAfterSecs * 1000, POLL_BACKOFF_MAX_MS);
  return Math.min(POLL_MS * 2 ** (misses - 1), POLL_BACKOFF_MAX_MS);
}

const FINDING = 'Finding your photos…';

const FAILURES: Record<SelfieFailure, string> = {
  no_face: "We couldn't find a face. Try again in good light.",
  bad_image: "That file isn't a photo we can read.",
  not_ready: 'The gallery is still starting up. Try again in a minute.',
};

interface Props {
  api: GuestApi;
  onSessionError: SessionErrorHandler;
  onDone(): void;
  onBack?: () => void;
}

type Camera = 'starting' | 'live' | 'off';

export function Selfie({ api, onSessionError, onDone, onBack }: Props) {
  const video = useRef<HTMLVideoElement>(null);
  const [camera, setCamera] = useState<Camera>('starting');
  const [status, setStatus] = useState<string | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [still, setStill] = useState<string | null>(null);
  const alive = useRef(true);
  const timer = useRef<ReturnType<typeof setTimeout> | undefined>(undefined);

  useEffect(() => {
    alive.current = true;
    let stream: MediaStream | null = null;
    const media = typeof navigator !== 'undefined' ? navigator.mediaDevices : undefined;
    if (!media?.getUserMedia) {
      setCamera('off');
    } else {
      media
        .getUserMedia({ video: { facingMode: 'user' }, audio: false })
        .then((s) => {
          if (!alive.current) {
            s.getTracks().forEach((t) => t.stop());
            return;
          }
          stream = s;
          const v = video.current;
          if (v) {
            v.srcObject = s;
            void v.play().catch(() => {});
          }
          setCamera('live');
        })
        .catch(() => alive.current && setCamera('off'));
    }
    return () => {
      alive.current = false;
      clearTimeout(timer.current);
      stream?.getTracks().forEach((t) => t.stop());
    };
  }, []);

  useEffect(() => () => void (still && URL.revokeObjectURL(still)), [still]);

  const working = status !== null;

  function fail(message: string) {
    setStatus(null);
    setStill(null);
    setError(message);
  }

  function poll(ticket: string) {
    let misses = 0;
    let failingFor = 0;
    const tick = async () => {
      if (!alive.current) return;
      let delay = POLL_MS;
      try {
        const s = await api.selfieStatus(ticket);
        if (!alive.current) return;
        misses = 0;
        failingFor = 0;
        switch (s.state) {
          case 'queued':
            setStatus(`You're #${s.position} in line`);
            break;
          case 'processing':
            setStatus(FINDING);
            break;
          case 'done':
            onDone();
            return;
          case 'failed':
            fail(FAILURES[s.reason]);
            return;
        }
      } catch (e) {
        if (!alive.current || onSessionError(e)) return;
        // A dropped connection, a busy tunnel (429) or a restarting server is retried, backing
        // off, for a while. Anything else (an unknown ticket after a restart, most often)
        // means the search is gone: retake.
        if (!isTransient(e)) {
          fail(RETAKE);
          return;
        }
        if (failingFor >= POLL_GIVE_UP_MS) {
          fail(errorMessage(e));
          return;
        }
        delay = pollDelay(++misses, e);
        failingFor += delay;
      }
      timer.current = setTimeout(tick, delay);
    };
    void tick();
  }

  async function send(jpeg: Blob) {
    setError(null);
    setStill(typeof URL.createObjectURL === 'function' ? URL.createObjectURL(jpeg) : null);
    setStatus(FINDING);
    try {
      const { ticket } = await api.uploadSelfie(jpeg);
      if (alive.current) poll(ticket);
    } catch (e) {
      if (!alive.current || onSessionError(e)) return;
      fail(e instanceof ApiError && e.code === 'models_not_ready' ? FAILURES.not_ready : errorMessage(e));
    }
  }

  async function capture() {
    const v = video.current;
    if (!v || working || !v.videoWidth) return;
    try {
      await send(await videoFrameToJpeg(v));
    } catch {
      fail(errorMessage(null));
    }
  }

  async function choose(e: Event) {
    const input = e.currentTarget as HTMLInputElement;
    const file = input.files?.[0];
    input.value = '';
    if (!file || working) return;
    let jpeg: Blob;
    try {
      jpeg = await fileToJpeg(file);
    } catch {
      fail(FAILURES.bad_image);
      return;
    }
    await send(jpeg);
  }

  const live = camera === 'live';

  return (
    <main class="selfie">
      <div class="selfie-top">
        {onBack && (
          <button type="button" class="link-btn" onClick={onBack} disabled={working}>
            <svg viewBox="0 0 24 24" width="20" height="20" aria-hidden="true">
              <path d="M15 5l-7 7 7 7" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" />
            </svg>
            Back to photos
          </button>
        )}
      </div>
      <h1 class="selfie-title">Take a selfie to find your photos</h1>
      <p class="selfie-sub">Face the camera in good light. Your selfie is only used to find you and is never stored.</p>

      <div class={`frame${live && !still ? ' is-live' : ''}${working ? ' is-working' : ''}`}>
        {camera !== 'off' && <video ref={video} class="frame-video" autoPlay muted playsInline aria-hidden="true" />}
        {still && <img class="frame-still" src={still} alt="" />}
        {!live && !still && (
          <div class="frame-empty" aria-hidden="true">
            {camera === 'starting' ? (
              <span class="spinner" />
            ) : (
              <svg viewBox="0 0 64 64" width="72" height="72">
                <circle cx="32" cy="24" r="11" fill="none" stroke="currentColor" stroke-width="2.5" />
                <path d="M12 54c2.5-10 10.5-15 20-15s17.5 5 20 15" fill="none" stroke="currentColor" stroke-width="2.5" stroke-linecap="round" />
              </svg>
            )}
          </div>
        )}
        {live && !still && <div class="frame-guide" aria-hidden="true" />}
        {working && (
          <div class="frame-status">
            <span class="spinner spinner-light" aria-hidden="true" />
            <p data-testid="selfie-status" aria-live="polite">
              {status}
            </p>
          </div>
        )}
      </div>

      {error && (
        <p class="alert selfie-error" role="alert">
          {error}
        </p>
      )}

      <div class="selfie-actions">
        {live && (
          <button type="button" class="btn btn-primary btn-block" data-testid="selfie-capture" onClick={capture} disabled={working}>
            <svg viewBox="0 0 24 24" width="20" height="20" aria-hidden="true">
              <path
                d="M4 8.5A1.5 1.5 0 015.5 7h2.2l1.3-2h6l1.3 2h2.2A1.5 1.5 0 0120 8.5v9a1.5 1.5 0 01-1.5 1.5h-13A1.5 1.5 0 014 17.5z"
                fill="none"
                stroke="currentColor"
                stroke-width="1.8"
                stroke-linejoin="round"
              />
              <circle cx="12" cy="13" r="3.4" fill="none" stroke="currentColor" stroke-width="1.8" />
            </svg>
            Take selfie
          </button>
        )}
        <label class={`btn btn-block ${live ? 'btn-ghost' : 'btn-primary'}${working ? ' is-disabled' : ''}`}>
          Upload a photo instead
          <input
            type="file"
            accept="image/*"
            class="visually-hidden"
            data-testid="selfie-file"
            onChange={choose}
            disabled={working}
          />
        </label>
      </div>
    </main>
  );
}
