// Files sent with a message: read here, whole, and carried in the message.
//
// The host saves each one in the sandbox and tells the agent where, and a
// picture goes to the model as well (see `hura-agent.mjs`). So all this side
// does is turn what was dropped, pasted or picked into base64, and refuse
// early what the host would refuse late: a message whose files come to more
// than one WebSocket frame can carry.

import type { ChatFile } from "../gen/ChatFile";
import type { ChatUpload } from "../gen/ChatUpload";

/// Kept in step with `UPLOAD_BYTES` in `hura-agent.mjs`.
export const UPLOAD_BYTES = 10 << 20;

/// A file waiting in the composer, with its size for the limit and the chip.
export type Attached = ChatUpload & { size: number; key: string };

let next = 0;

export function read(file: File): Promise<Attached> {
  return new Promise((resolve, reject) => {
    const reader = new FileReader();
    reader.onerror = () => reject(reader.error ?? new Error(`Could not read ${file.name}`));
    reader.onload = () => {
      // A data URL, of which the part after the comma is the base64.
      const url = String(reader.result);
      resolve({
        // A pasted screenshot is named `image.png` by WebKit, or nothing at all.
        name: file.name || "pasted",
        mime: file.type || "application/octet-stream",
        data: url.slice(url.indexOf(",") + 1),
        size: file.size,
        key: `f${next++}`,
      });
    };
    reader.readAsDataURL(file);
  });
}

/// The pictures the host sends the model as pictures, and so keeps the bytes
/// of for a window to draw; anything else it keeps as a path. Kept in step
/// with `PICTURE_TYPES` and `PICTURE_BASE64` in `hura-agent.mjs`.
const PICTURE_TYPES = new Set(["image/png", "image/jpeg", "image/gif", "image/webp"]);
const PICTURE_BASE64 = 5 << 20;

/// A file being sent, as the transcript will keep it once the host has it:
/// what a message on its way draws, so it looks the same when the host's copy
/// takes its place. Its path is not known yet, and its name stands in.
export function sentAs(f: Attached): ChatFile {
  const picture = PICTURE_TYPES.has(f.mime) && f.data.length <= PICTURE_BASE64;
  return { name: f.name, path: f.name, mime: f.mime, size: f.size, data: picture ? f.data : null };
}

export function isPicture(mime: string): boolean {
  return mime.startsWith("image/");
}

export function size(bytes: number): string {
  if (bytes < 1024) return `${bytes} B`;
  if (bytes < 1 << 20) return `${Math.round(bytes / 1024)} KB`;
  return `${(bytes / (1 << 20)).toFixed(1)} MB`;
}
