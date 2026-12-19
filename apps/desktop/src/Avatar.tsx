// A person's picture, where their tracker has one, and their initials in the
// same circle where it has none, until it has been read, and when it could
// not be.
//
// A picture is read as a pull request's images are (see `Markdown.tsx`): by
// hura cloud, through the tracker, from where the tracker keeps them. The
// window loads nothing from the network itself.

import { createContext, useContext, useEffect, useState } from "react";

import { api } from "./api";

/// The tracker the people on screen are from, whose pictures are read
/// through it. Where there is none, everybody is initials.
export const PeopleFrom = createContext<string | null>(null);

// Each picture once per window: a pull request is read again on every
// refresh, and the same few people are on every line of it. One that could
// not be read is asked for again after a while, not on every refresh.
const asked = new Map<string, Promise<void>>();
const pictures = new Map<string, string>();
const AGAIN = 10 * 60 * 1000;

/// A picture's address as the same picture: GHE.com signs each one afresh
/// on every read (`token=`), which is not a different face.
function keyOf(tracker: string, url: string): string {
  try {
    const u = new URL(url);
    u.searchParams.delete("token");
    return `${tracker}\u0000${u.href}`;
  } catch {
    return `${tracker}\u0000${url}`;
  }
}

function read(tracker: string, url: string, key: string): Promise<void> {
  let reading = asked.get(key);
  if (!reading) {
    reading = api.avatar(tracker, url).then(
      (p) => void pictures.set(key, `data:${p.mime};base64,${p.data}`),
      () => void setTimeout(() => asked.delete(key), AGAIN),
    );
    asked.set(key, reading);
  }
  return reading;
}

/// Up to two letters, from the first two words of a name, a login's words
/// too: `tobias-wadseth` is TW.
export function initials(name: string): string {
  return (
    name
      .split(/[\s._-]+/)
      .filter(Boolean)
      .slice(0, 2)
      .map((w) => w[0]!.toUpperCase())
      .join("") || "?"
  );
}

export function Avatar({
  name,
  url,
  className,
  title,
}: {
  name: string;
  /// The person's `avatar`, which only names the picture.
  url?: string | null;
  className?: string;
  title?: string;
}) {
  const tracker = useContext(PeopleFrom);
  const key = tracker && url ? keyOf(tracker, url) : null;
  const [, arrived] = useState(0);
  useEffect(() => {
    if (!tracker || !url || !key || pictures.has(key)) return;
    let live = true;
    void read(tracker, url, key).then(() => live && pictures.has(key) && arrived((n) => n + 1));
    return () => {
      live = false;
    };
  }, [tracker, url, key]);
  const picture = key ? pictures.get(key) : undefined;
  return (
    <span className={["avatar", className, picture && "pictured"].filter(Boolean).join(" ")} title={title} aria-hidden>
      {picture ? <img src={picture} alt="" draggable={false} /> : initials(name)}
    </span>
  );
}
