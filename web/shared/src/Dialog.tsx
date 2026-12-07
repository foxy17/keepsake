import type { ComponentChildren } from 'preact';
import { useEffect, useRef } from 'preact/hooks';
import './Dialog.css';
import { Icon } from './Icon';

const FOCUSABLE = 'button:not([disabled]), input:not([disabled]), select:not([disabled]), textarea:not([disabled]), a[href], [tabindex]:not([tabindex="-1"])';

/**
 * A modal card on a native `<dialog>` opened with `showModal()`, so Tab stays inside it and the
 * page behind is inert. Escape or a click on the backdrop closes it. Focus goes to the element
 * marked `data-autofocus` (else the first control) and returns to the opener on close, if it
 * is still on the page. Put the buttons in a `.dialog-actions` row.
 */
export function Dialog(props: { title: string; children: ComponentChildren; onClose: () => void; sheet?: boolean }) {
  const ref = useRef<HTMLDialogElement>(null);
  const onClose = useRef(props.onClose);
  onClose.current = props.onClose;
  // Where the press started: a drag from inside the card out to the backdrop must not close it.
  const downOnBackdrop = useRef(false);

  useEffect(() => {
    const d = ref.current;
    if (!d) return;
    const opener = document.activeElement instanceof HTMLElement ? document.activeElement : null;
    const native = typeof d.showModal === 'function';
    if (native) {
      if (!d.open) d.showModal();
    } else {
      // No modal support (e.g. jsdom): at least show it.
      d.setAttribute('open', '');
    }
    const first = d.querySelector<HTMLElement>('[data-autofocus]') ?? d.querySelector<HTMLElement>(FOCUSABLE);
    first?.focus();

    const cancel = (e: Event) => {
      e.preventDefault();
      onClose.current();
    };
    const key = (e: KeyboardEvent) => {
      if (!native && e.key === 'Escape') onClose.current();
      if (e.key === 'Tab') {
        const controls = Array.from(d.querySelectorAll<HTMLElement>(FOCUSABLE)).filter(el => el.getClientRects().length);
        const edge = e.shiftKey ? controls[0] : controls.at(-1);
        if (edge && document.activeElement === edge) {
          e.preventDefault();
          (e.shiftKey ? controls.at(-1) : controls[0])?.focus();
        }
      }
    };
    d.addEventListener('cancel', cancel);
    d.addEventListener('keydown', key);
    return () => {
      d.removeEventListener('cancel', cancel);
      d.removeEventListener('keydown', key);
      if (native && d.open) d.close();
      if (opener?.isConnected) opener.focus();
    };
  }, []);

  return (
    <dialog
      ref={ref}
      class={props.sheet ? 'modal sheet' : 'modal'}
      aria-label={props.title}
      // The dialog element itself is only the target on its backdrop; the card fills the rest.
      onPointerDown={(e) => (downOnBackdrop.current = e.target === e.currentTarget)}
      onClick={(e) => {
        if (e.target === e.currentTarget && downOnBackdrop.current) props.onClose();
        downOnBackdrop.current = false;
      }}
    >
      <div class={props.sheet ? 'sheet-body' : 'card dialog'}>
        <h2>{props.title}</h2>
        {props.sheet && <button class="icon-button sheet-close" type="button" aria-label="Close" onClick={props.onClose}><Icon name="close" /></button>}
        {props.children}
      </div>
    </dialog>
  );
}
