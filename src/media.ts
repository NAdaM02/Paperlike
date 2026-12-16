/* Note media by content key (src-tauri/src/media.rs). The bytes stay in Rust; the
   editor holds keys like "media/0123456789abcdef.pdf" and loads bytes by URL. */
import { convertFileSrc, invoke } from "@tauri-apps/api/core";
import { open } from "@tauri-apps/plugin-dialog";

export type MediaInfo = { mime: string; size: number };
export type Imported = MediaInfo & { key: string; name: string };

/** Print page (paperlike-render) serves media here. The editor leaves this unset and uses `plmedia`. */
let mediaRoot: string | null = null;

export function setMediaBase(root: string | null) {
  mediaRoot = root ? root.replace(/\/$/, "") : null;
}

/** The URL of a key: images use it as `src`, pdf.js fetches ranges from it. */
export function mediaUrl(key: string): string {
  const name = key.replace(/^media\//, "");
  if (mediaRoot) return `${mediaRoot}/${encodeURIComponent(name)}`;
  return convertFileSrc(name, "plmedia");
}

/** A file from disk (picked or dropped) into the store; errors are codes like "file-missing". */
export function importMedia(path: string): Promise<Imported> {
  return invoke<Imported>("media_import", { path });
}

/** Files picked in the system dialog, brought into the store. `failed` lists the names that couldn't be read. */
export async function pickMedia(kind: "image" | "pdf", multiple: boolean): Promise<{ items: Imported[]; failed: string[] }> {
  const filters =
    kind === "pdf"
      ? [{ name: "PDF", extensions: ["pdf"] }]
      : [{ name: "Pictures", extensions: ["png", "jpg", "jpeg", "gif", "bmp", "webp"] }];
  const picked = await open({ multiple, directory: false, filters }).catch(() => null);
  const paths = Array.isArray(picked) ? picked : picked ? [picked] : [];
  const items: Imported[] = [];
  const failed: string[] = [];
  for (const p of paths) {
    try {
      items.push(await importMedia(p));
    } catch {
      failed.push(p.split(/[\\/]/).pop() || p);
    }
  }
  return { items, failed };
}

/** Bytes made here (a pasted picture, joined PDF pages). Sent raw, not as text. */
export function putMedia(bytes: Uint8Array, ext: string): Promise<Imported> {
  return invoke<Imported>("media_put", bytes, { headers: { "x-ext": ext } });
}

/** A picture on the system clipboard the webview didn't hand over, or null. */
export function clipboardImage(): Promise<Imported | null> {
  return invoke<Imported | null>("clipboard_image");
}

/** All bytes of a key; only for work that needs them in the page (pdf-lib joins). */
export async function mediaBytes(key: string): Promise<Uint8Array> {
  const res = await fetch(mediaUrl(key));
  if (!res.ok) throw new Error(`media-missing: ${key}`);
  return new Uint8Array(await res.arrayBuffer());
}

/** A GIF or WebP: still on its first frame in previews, moving in the editor. */
export function isMotion(info: MediaInfo | undefined): boolean {
  return info?.mime === "image/gif" || info?.mime === "image/webp";
}

export function openMedia(key: string, name: string) {
  return invoke<{ how: "opened" | "shown" }>("media_open", { key, name });
}

export function saveMediaAs(key: string, dest: string) {
  return invoke<void>("media_save_as", { key, dest });
}

/** Saves a stored file into the Downloads folder under its name (never overwriting); returns the path. */
export function saveToDownloads(key: string, name: string) {
  return invoke<string>("media_save_to_downloads", { key, name });
}

/** Natural size of a picture URL. */
export function imageSizeOf(url: string): Promise<{ width: number; height: number }> {
  return new Promise((resolve, reject) => {
    const img = new Image();
    img.crossOrigin = "anonymous";
    img.onload = () => resolve({ width: img.naturalWidth || 1, height: img.naturalHeight || 1 });
    img.onerror = () => reject(new Error("Couldn't read that picture."));
    img.src = url;
  });
}
