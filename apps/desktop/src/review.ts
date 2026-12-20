// A worktree's review: remarks written against lines of its diffs, which go to
// its agent as one message and are then forgotten -- see `hura_core::comments`
// for why it is one message and why the server keeps them.
//
// The server holds the review; this keeps every pane that shows it saying the
// same thing. A remark is written in a diff tab and sent from the Git tab, and
// either can be open beside the other, so a change made through one is
// published to all of them rather than each reading the server on a timer.

import { useCallback, useEffect, useState } from "react";

import { api } from "./api";
import { keyFor, Remembered } from "./cache";
import type { Comment } from "./gen/Comment";
import type { NewComment } from "./gen/NewComment";

const CHANGED = "hura.review";

/// Each worktree's review as last read or changed, so a pane opened later
/// draws it at once.
const reviews = new Remembered<Comment[]>(50);

function publish(key: string, comments: Comment[]) {
  reviews.set(key, comments);
  window.dispatchEvent(new CustomEvent(CHANGED, { detail: key }));
}

/// The worktree's review, read once when the first pane showing it opens, and
/// what can be done to it. Each action answers with the review as the server
/// has it afterwards, which is what every pane then shows.
export function useReview(server: string, name: string) {
  const key = keyFor(server, name);
  const [comments, setComments] = useState<Comment[]>(() => reviews.get(key) ?? []);

  useEffect(() => {
    setComments(reviews.get(key) ?? []);
    const changed = (e: Event) => {
      if ((e as CustomEvent<string>).detail === key) setComments(reviews.get(key) ?? []);
    };
    window.addEventListener(CHANGED, changed);
    return () => window.removeEventListener(CHANGED, changed);
  }, [key]);

  const reload = useCallback(
    () => api.comments(server, name).then((c) => publish(key, c)),
    [server, name, key],
  );
  const add = useCallback(
    (comment: NewComment) => api.comment(server, name, comment).then((c) => publish(key, c)),
    [server, name, key],
  );
  const remove = useCallback(
    (id: number) => api.uncomment(server, name, id).then((c) => publish(key, c)),
    [server, name, key],
  );
  /// Send it to the agent, and answer with the message that was sent. The
  /// server forgets the review as it sends it, so every pane empties.
  const send = useCallback(async () => {
    const message = await api.sendComments(server, name);
    publish(key, []);
    return message;
  }, [server, name, key]);

  return { comments, reload, add, remove, send };
}
