import { useEffect, useState } from 'preact/hooks';
import './navigation.css';

export { PhotoDialog, type GallerySource } from './PhotoDialog';
export { Dialog } from './Dialog';

const phoneQuery = '(max-width: 719px)';

export function usePhoneLayout() {
  const [phone, setPhone] = useState(() => window.matchMedia?.(phoneQuery).matches ?? false);
  useEffect(() => {
    const media = window.matchMedia?.(phoneQuery);
    if (!media) return;
    const update = () => setPhone(media.matches);
    update();
    media.addEventListener('change', update);
    return () => media.removeEventListener('change', update);
  }, []);
  return phone;
}

export { Icon } from './Icon';
