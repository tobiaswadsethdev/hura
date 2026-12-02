import { Attach, Close } from "../icons";
import { Zoomable } from "../Picture";
import { type Attached, isPicture, size } from "./files";

/// The files waiting in the composer: a picture as itself, anything else as
/// its name, each with a way out of the message.
export function AttachedFiles({ files, onRemove }: { files: Attached[]; onRemove: (key: string) => void }) {
  if (!files.length) return null;
  return (
    <ul className="chat-attached">
      {files.map((f) => (
        <li key={f.key} title={`${f.name}, ${size(f.size)}`}>
          {isPicture(f.mime) ? (
            <Zoomable src={`data:${f.mime};base64,${f.data}`} alt={f.name} />
          ) : (
            <span className="chat-file">
              <Attach />
              {f.name}
            </span>
          )}
          <button className="chat-unattach" title="Take it out of the message" onClick={() => onRemove(f.key)}>
            <Close aria-label={`Remove ${f.name}`} />
          </button>
        </li>
      ))}
    </ul>
  );
}
