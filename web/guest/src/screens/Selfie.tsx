import type { SelfieFailure } from '@photofinder/shared';
import { useEffect, useRef, useState } from 'preact/hooks';
import { ApiError, RETAKE, errorMessage, isTransient, type GuestApi } from '../api';
import type { SessionErrorHandler } from '../app';
import { fileToJpeg, videoFrameToJpeg } from '../lib/selfie';
import './Selfie.css';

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
const FINDING_MEMBER = 'Finding their photos…';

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
  /** The event's name, shown above the heading so the guest knows where they are. */
  eventName?: string;
  /** The photo is of a family member, not the guest: sent with `member`, worded for them. */
  member?: boolean;
}

type Camera = 'starting' | 'live' | 'off';

export const MEMBER_TITLE = 'Take a photo of your family member';

export function Selfie({ api, onSessionError, onDone, onBack, eventName, member = false }: Props) {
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
            setStatus(member ? FINDING_MEMBER : FINDING);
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
    setStatus(member ? FINDING_MEMBER : FINDING);
    try {
      const { ticket } = await (member ? api.uploadSelfie(jpeg, { member: true }) : api.uploadSelfie(jpeg));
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
  const noCamera = camera === 'off';

  const chooseButton = (
    <label class={`btn btn-block ${live ? 'btn-ghost' : 'btn-primary'}${working ? ' is-disabled' : ''}`}>
      {noCamera ? 'Choose photo' : 'Upload a photo instead'}
      <input type="file" accept="image/*" class="visually-hidden" data-testid="selfie-file" onChange={choose} disabled={working} />
    </label>
  );

  const errorAlert = error && (
    <p class="alert selfie-error" role="alert">
      {error}
    </p>
  );

  const eventLine = eventName && (
    <p class="selfie-event" data-testid="selfie-event">
      {eventName}
    </p>
  );

  // No camera: a photo from the device is the only way in, so lead with it instead of an empty frame.
  if (noCamera) {
    return (
      <main class="selfie is-no-camera">
        <div class="selfie-top">{onBack && backButton(onBack, working)}</div>
        <div class="selfie-body">
          {eventLine}
          <h1 class="selfie-title">{member ? MEMBER_TITLE : 'Choose a photo of yourself'}</h1>
          <p class="selfie-sub">
            {member
              ? 'Choose a clear photo with just their face. It is only used to find them and is never stored.'
              : 'Choose a clear photo with just your face. Your selfie is only used to find you and is never stored.'}
          </p>
          <div class="selfie-actions is-first">{chooseButton}</div>
          {errorAlert}
          {(still || working) && (
            <div class={`frame${working ? ' is-working' : ''}`}>
              {still && <img class="frame-still" src={still} alt="" />}
              {working && <FrameStatus status={status} />}
            </div>
          )}
        </div>
      </main>
    );
  }

  return (
    <main class="selfie">
      <div class="selfie-top">{onBack && backButton(onBack, working)}</div>
      {eventLine}
      <h1 class="selfie-title">{member ? MEMBER_TITLE : 'Take a selfie to find your photos'}</h1>
      <p class="selfie-sub">
        {member
          ? 'Ask them to face the camera in good light. Their photo is only used to find them and is never stored.'
          : 'Face the camera in good light. Your selfie is only used to find you and is never stored.'}
      </p>

      <div class={`frame${live && !still ? ' is-live' : ''}${working ? ' is-working' : ''}`}>
        <video ref={video} class="frame-video" autoPlay muted playsInline aria-hidden="true" />
        {still && <img class="frame-still" src={still} alt="" />}
        {!live && !still && (
          <div class="frame-empty" aria-hidden="true">
            <span class="spinner" />
          </div>
        )}
        {live && !still && <div class="frame-guide" aria-hidden="true" />}
        {working && <FrameStatus status={status} />}
      </div>

      {errorAlert}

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
            {member ? 'Take photo' : 'Take selfie'}
          </button>
        )}
        {chooseButton}
      </div>
    </main>
  );
}

function backButton(onBack: () => void, disabled: boolean) {
  return (
    <button type="button" class="link-btn" onClick={onBack} disabled={disabled}>
      <svg viewBox="0 0 24 24" width="20" height="20" aria-hidden="true">
        <path d="M15 5l-7 7 7 7" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" />
      </svg>
      Back to photos
    </button>
  );
}

function FrameStatus({ status }: { status: string | null }) {
  return (
    <div class="frame-status">
      <span class="spinner spinner-light" aria-hidden="true" />
      <p data-testid="selfie-status" aria-live="polite">
        {status}
      </p>
    </div>
  );
}
