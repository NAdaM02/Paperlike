import { useEffect, useRef } from "react";

/** GIF bytes in base64 start with GIF87a / GIF89a. */
export function isGifBase64(b64: string): boolean {
  return b64.startsWith("R0lGO");
}

/** WebP bytes in base64 start with RIFF. */
function isWebpBase64(b64: string): boolean {
  return b64.startsWith("UklG");
}

/** Mime for picture bytes in base64, so a WebP is not served as a GIF. */
export function imageMime(b64: string): string {
  if (isGifBase64(b64)) return "image/gif";
  if (b64.startsWith("iVBOR")) return "image/png";
  if (b64.startsWith("/9j/")) return "image/jpeg";
  if (isWebpBase64(b64)) return "image/webp";
  if (b64.startsWith("Qk")) return "image/bmp";
  return "image/png";
}

export function imageDataUrl(b64: string): string {
  return `data:${imageMime(b64)};base64,${b64}`;
}

/**
 * A note picture from its media URL. `still` keeps a GIF or WebP on its first frame,
 * the way PDF Preview and export show it; otherwise it is a normal (moving) image.
 */
export function StillImage({
  src,
  still,
  style,
  className,
}: {
  src: string;
  still: boolean;
  style?: React.CSSProperties;
  className?: string;
}) {
  const ref = useRef<HTMLCanvasElement>(null);
  useEffect(() => {
    if (!still) return;
    const img = new Image();
    img.crossOrigin = "anonymous";
    img.onload = () => {
      const canvas = ref.current;
      if (!canvas) return;
      canvas.width = img.naturalWidth || 1;
      canvas.height = img.naturalHeight || 1;
      canvas.getContext("2d")?.drawImage(img, 0, 0);
    };
    img.src = src;
  }, [src, still]);
  if (!still) {
    return <img className={className} src={src} crossOrigin="anonymous" alt="" draggable={false} style={style} />;
  }
  return <canvas ref={ref} className={className} style={style} />;
}
