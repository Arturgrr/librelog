import { convertFileSrc } from "@tauri-apps/api/core";

let last: { path: string; image: Promise<ImageBitmap> } | null = null;

/**
 * A background picture, loaded as bytes and not as an <img> from another
 * origin, so the canvas it is drawn on can still be exported.
 */
export function loadBackdrop(path: string): Promise<ImageBitmap> {
  if (last?.path === path) return last.image;
  const image = (async () => {
    const response = await fetch(convertFileSrc(path));
    if (!response.ok) throw new Error(response.statusText);
    return createImageBitmap(await response.blob());
  })();
  last = { path, image };
  // Tried again the next time.
  image.catch(() => {
    if (last?.image === image) last = null;
  });
  return image;
}
