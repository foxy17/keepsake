import { createContext, type ComponentChildren } from 'preact';
import { useContext, useEffect, useState } from 'preact/hooks';
import { Icon, PhotoDialog, type GallerySource } from '@photofinder/shared/navigation';
import { useApi } from '../api';
import './Enlarge.css';

type Props = {
  name: string;
  children?: ComponentChildren;
} & ({ src: string } | { eventId: number; id: number; page?: () => number[] });

const OpenViewer = createContext<((gallery: GallerySource) => void) | null>(null);

export function PhotoViewer({ children }: { children: ComponentChildren }) {
  const [gallery, setGallery] = useState<GallerySource>();
  useEffect(() => {
    const close = () => setGallery(undefined);
    window.addEventListener('hashchange', close);
    return () => window.removeEventListener('hashchange', close);
  }, []);
  return <OpenViewer.Provider value={setGallery}>
    {children}
    {gallery && <PhotoDialog {...gallery} close={() => setGallery(undefined)} />}
  </OpenViewer.Provider>;
}

export function Enlarge(props: Props) {
  const api = useApi();
  const show = useContext(OpenViewer);
  function open() {
    const ids = 'src' in props ? [] : props.page?.() ?? [props.id];
    show?.({
      name: props.name, count: ids.length, start: 'src' in props ? 0 : ids.indexOf(props.id),
      source: (i, small) => 'src' in props ? props.src : small
        ? api.eventPhotoThumbUrl(props.eventId, ids[i]) : api.photoPreviewUrl(props.eventId, ids[i]),
    });
  }

  return (
    <button type="button" class={props.children ? 'view-thumb' : 'view-expand'} aria-label={'Enlarge ' + props.name}
      aria-haspopup="dialog" onClick={(e) => { e.stopPropagation(); e.currentTarget.focus(); open(); }}>
      {props.children ?? <Icon name="eye" />}
    </button>
  );
}
