// hura cloud, on a screen of its own: signing this computer in with an
// emailed code or with Apple in the browser, and once in, the account and the devices signed in to it.
//
// Its own destination rather than a section of the settings screen, as it is
// its own tab on the phone: settings are answers about this window and this
// server, and an account is somewhere you go to sign in or out.
//
// Trackers need it: they are kept and read on the account, the same on every
// device, and the trackers section of the settings screen is empty until this
// computer signs in. Everything else in hura works signed out.

import { useEffect, useRef, useState } from "react";

import { api, messageOf } from "./api";
import { Waiting } from "./Empty";
import type { CloudAccount } from "./gen/CloudAccount";
import type { CloudDevice } from "./gen/CloudDevice";
import type { CloudStatus } from "./gen/CloudStatus";
import { Account as AccountGlyph, Forget } from "./icons";
import { Screen } from "./Screen";

export function AccountScreen({
  onChanged,
  onClose,
}: {
  /// Signed in or out: whether there are trackers to show now.
  onChanged: (signedIn: boolean) => void;
  onClose: () => void;
}) {
  return (
    <Screen icon={AccountGlyph} title="Account" narrow onClose={onClose}>
      <AccountSection onChanged={onChanged} />
    </Screen>
  );
}

function AccountSection({
  onChanged,
}: {
  /// Signed in or out: whether there are trackers to show now.
  onChanged: (signedIn: boolean) => void;
}) {
  // `undefined` until the session file has been read.
  const [status, setStatus] = useState<CloudStatus | null | undefined>(undefined);

  useEffect(() => {
    api.cloudStatus().then(setStatus, () => setStatus(null));
  }, []);

  const changed = (next: CloudStatus | null) => {
    setStatus(next);
    onChanged(next !== null);
  };

  return (
    <section className="setting-group panel account">
      {/* What the account is, under a screen already titled "account". */}
      <h3>hura cloud</h3>
      {status === undefined && <Waiting />}
      {status === null && <SignIn onSignedIn={changed} />}
      {status && <SignedIn status={status} onSignedOut={() => changed(null)} />}
    </section>
  );
}

/// An address, then the code emailed to it; or Apple, in the browser.
function SignIn({ onSignedIn }: { onSignedIn: (status: CloudStatus) => void }) {
  const [email, setEmail] = useState("");
  // Waiting for the browser to come back from Apple.
  const [apple, setApple] = useState(false);
  const [sentTo, setSentTo] = useState<string | null>(null);
  const [code, setCode] = useState("");
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);

  const run = async (work: () => Promise<void>) => {
    setBusy(true);
    setError(null);
    try {
      await work();
    } catch (e) {
      setError(messageOf(e));
    } finally {
      setBusy(false);
    }
  };

  const send = (to: string) =>
    run(async () => {
      await api.cloudSendCode(to);
      setSentTo(to.trim());
    });

  const digits = code.replace(/\D/g, "");

  // Left while the browser is still out: stop waiting for it.
  useEffect(() => () => void api.cloudCancelApple(), []);

  const signInWithApple = async () => {
    setApple(true);
    setError(null);
    try {
      onSignedIn(await api.cloudSignInWithApple());
    } catch (e) {
      const message = messageOf(e);
      if (message !== "cancelled") setError(message);
    } finally {
      setApple(false);
    }
  };

  return (
    <>
      <p className="hint">
        Sign in to hura cloud to use trackers: your tickets and pull requests, kept in one place
        and the same on every device you sign in on, with notifications when they change.
      </p>
      {apple ? (
        <>
          <p className="hint">Finish signing in with Apple in your browser, then come back here.</p>
          <div className="setting-actions">
            <button className="quiet" onClick={() => void api.cloudCancelApple()}>
              Cancel
            </button>
          </div>
        </>
      ) : sentTo === null ? (
        <>
          <label>
            <span>Email</span>
            <input
              type="email"
              value={email}
              placeholder="you@example.com"
              onChange={(e) => setEmail(e.target.value)}
              onKeyDown={(e) => {
                if (e.key === "Enter" && email.includes("@")) void send(email);
              }}
            />
          </label>
          <div className="setting-actions">
            <button className="quiet" disabled={busy} onClick={() => void signInWithApple()}>
              Sign In with Apple
            </button>
            <button className="go" disabled={busy || !email.includes("@")} onClick={() => void send(email)}>
              {busy ? "Sending…" : "Email Me a Code"}
            </button>
          </div>
        </>
      ) : (
        <>
          <p className="hint">
            A code was sent to <strong>{sentTo}</strong>. It works for ten minutes, once.
          </p>
          <label>
            <span>Code</span>
            <input
              value={code}
              placeholder="Six digits"
              inputMode="numeric"
              autoComplete="one-time-code"
              autoFocus
              onChange={(e) => setCode(e.target.value)}
              onKeyDown={(e) => {
                if (e.key === "Enter" && digits.length === 6) {
                  void run(async () => onSignedIn(await api.cloudVerify(sentTo, digits)));
                }
              }}
            />
          </label>
          <div className="setting-actions">
            <button className="quiet" disabled={busy} onClick={() => void send(sentTo)}>
              Send Another
            </button>
            <button
              className="quiet"
              disabled={busy}
              onClick={() => {
                setSentTo(null);
                setCode("");
                setError(null);
              }}
            >
              Use Another Address
            </button>
            <button
              className="go"
              disabled={busy || digits.length !== 6}
              onClick={() => void run(async () => onSignedIn(await api.cloudVerify(sentTo, digits)))}
            >
              {busy ? "Signing In…" : "Sign In"}
            </button>
          </div>
        </>
      )}
      {error && <p className="error">{error}</p>}
    </>
  );
}

/// Who this computer is signed in as, and the account's devices.
function SignedIn({
  status,
  onSignedOut,
}: {
  status: CloudStatus;
  onSignedOut: () => void;
}) {
  const [account, setAccount] = useState<CloudAccount | null>(null);
  const [devices, setDevices] = useState<CloudDevice[] | null>(null);
  const [busy, setBusy] = useState<string | null>(null);
  const [error, setError] = useState<string | null>(null);
  // Where the export was saved, once it has been.
  const [saved, setSaved] = useState<string | null>(null);
  // Asked once more before the account goes.
  const [deleting, setDeleting] = useState(false);
  // Read through a ref: a new callback each render is not a reason to ask
  // the service again.
  const signedOut = useRef(onSignedOut);
  signedOut.current = onSignedOut;

  // Back from Stripe in the browser: the plan may have changed.
  useEffect(() => {
    const again = () => void api.cloudAccount().then(setAccount, () => {});
    window.addEventListener("focus", again);
    return () => window.removeEventListener("focus", again);
  }, []);

  useEffect(() => {
    let live = true;
    Promise.all([api.cloudAccount(), api.cloudDevices()]).then(
      ([a, d]) => {
        if (!live) return;
        setAccount(a);
        setDevices(d);
      },
      async (e) => {
        if (!live) return;
        setError(messageOf(e));
        // Signed out from another device: the session is gone here too.
        if ((await api.cloudStatus()) === null) signedOut.current();
      },
    );
    return () => {
      live = false;
    };
  }, []);

  const act = async (what: string, work: () => Promise<void>) => {
    setBusy(what);
    setError(null);
    try {
      await work();
    } catch (e) {
      setError(messageOf(e));
    } finally {
      setBusy(null);
    }
  };

  return (
    <>
      <label>
        <span>Email</span>
        <span className="value">{status.email}</span>
      </label>
      {account && (
        <label>
          <span>Plan</span>
          <span className="value">{planText(account)}</span>
        </label>
      )}
      {account && appStoreLive(account) && !live(account) ? (
        <div className="setting-actions">
          <span className="hint">
            Bought on an iPhone: change or cancel it there, in Settings, under your Apple Account's
            subscriptions.
          </span>
        </div>
      ) : account?.can_subscribe && (
        <div className="setting-actions">
          <span className="hint">
            {live(account)
              ? "Change your plan or card, cancel, or see your invoices, at Stripe."
              : "Pro reads your trackers every minute, and at once when GitHub or Jira says something changed, with no limit on trackers or filters. Free reads one tracker, with up to three filters, once an hour. Subscribe at Stripe, in your browser."}
          </span>
          <button
            className={live(account) ? "quiet" : "go"}
            disabled={busy !== null}
            onClick={() => void act("billing", () => api.cloudBilling(live(account)))}
          >
            {live(account) ? "Manage Subscription" : "Upgrade"}
          </button>
        </div>
      )}

      <h4>Devices</h4>
      {devices === null && !error && <Waiting />}
      {devices?.map((d) => (
        // Two lines, as a device is listed under an Apple Account: the name,
        // and under it what it is and when it was last seen. One line was four
        // columns, and no width for them lined up whatever the names were.
        <div key={d.id} className="row device">
          <span className="device-text">
            <span className="row-name">{d.name}</span>
            <span className="hint">
              {d.platform} · {d.current ? "This computer" : `Last seen ${ago(d.last_seen_at)}`}
            </span>
          </span>
          <span className="row-actions">
            {!d.current && (
              <button
                className="quiet-icon danger"
                disabled={busy !== null}
                title={`Sign ${d.name} Out`}
                onClick={() =>
                  void act(`device:${d.id}`, async () => setDevices(await api.cloudSignOutDevice(d.id)))
                }
              >
                <Forget aria-label={`Sign ${d.name} Out`} />
              </button>
            )}
          </span>
        </div>
      ))}

      <h4>Your Data</h4>
      <div className="setting-actions">
        <span className="hint">
          {saved ? (
            <>
              Saved to <strong>{saved}</strong>.
            </>
          ) : (
            "Everything hura cloud keeps about you, as a JSON file. Tokens are never included."
          )}
        </span>
        <button
          className="quiet"
          disabled={busy !== null}
          onClick={() => void act("export", async () => setSaved(await api.cloudExport()))}
        >
          {busy === "export" ? "Exporting…" : "Export"}
        </button>
      </div>
      {deleting ? (
        <div className="setting-actions">
          <span className="hint">
            This deletes the account, its trackers and their tokens, and signs out every device, for
            good. It cannot be undone.
            {account &&
              appStoreLive(account) &&
              " Your App Store subscription is Apple's to cancel: do that on your iPhone first, or it goes on renewing."}
          </span>
          <button className="quiet" disabled={busy !== null} onClick={() => setDeleting(false)}>
            Keep It
          </button>
          <button
            className="quiet danger"
            disabled={busy !== null}
            onClick={() =>
              void act("delete", async () => {
                await api.cloudDeleteAccount();
                onSignedOut();
              })
            }
          >
            {busy === "delete" ? "Deleting…" : "Delete for Good"}
          </button>
        </div>
      ) : (
        <div className="setting-actions">
          <span className="hint">Delete the account and everything in it, on every device.</span>
          <button className="quiet danger" disabled={busy !== null} onClick={() => setDeleting(true)}>
            Delete Account…
          </button>
        </div>
      )}

      <div className="setting-actions">
        <span className="hint">
          Signed out, this computer has no trackers. Your account keeps them for when you sign in again.
        </span>
        <button
          className="quiet danger"
          disabled={busy !== null}
          onClick={() =>
            void act("sign-out", async () => {
              await api.cloudSignOut();
              onSignedOut();
            })
          }
        >
          {busy === "sign-out" ? "Signing Out…" : "Sign Out"}
        </button>
      </div>
      {error && <p className="error">{error}</p>}
    </>
  );
}

/// Whether the account's subscription is one it is paying for (or Stripe is
/// still retrying the card for).
function live(account: CloudAccount): boolean {
  const status = account.subscription?.status;
  return status === "active" || status === "trialing" || status === "past_due";
}

/// Whether the account pays through the App Store, bought on an iPhone (or
/// Apple is still retrying the card, with the plan kept on).
function appStoreLive(account: CloudAccount): boolean {
  const status = account.app_store?.status;
  return status === "active" || status === "grace_period";
}

/// The plan, and what is next for its subscription.
function planText(account: CloudAccount): string {
  const plan = account.plan.charAt(0).toUpperCase() + account.plan.slice(1);
  const apple = account.app_store;
  if (apple && appStoreLive(account) && !live(account)) {
    if (apple.status === "grace_period") return `${plan} · the App Store could not take the last payment`;
    const end = apple.expires_at ? new Date(Number(apple.expires_at) * 1000).toLocaleDateString() : null;
    if (!end) return `${plan} · through the App Store`;
    return `${plan} · through the App Store, ${apple.auto_renew ? "renews" : "ends"} ${end}`;
  }
  const sub = account.subscription;
  if (!sub || !live(account)) return plan;
  if (sub.status === "past_due") return `${plan} · the last payment failed: update your card`;
  const end = sub.current_period_end
    ? new Date(Number(sub.current_period_end) * 1000).toLocaleDateString()
    : null;
  if (!end) return plan;
  return sub.cancel_at_period_end ? `${plan} · ends ${end}` : `${plan} · renews ${end}`;
}

/// How long ago, in the largest unit that fits.
function ago(seconds: number): string {
  const s = Math.max(0, Date.now() / 1000 - seconds);
  if (s < 90) return "just now";
  if (s < 90 * 60) return `${Math.round(s / 60)} minutes ago`;
  if (s < 36 * 3600) return `${Math.round(s / 3600)} hours ago`;
  return `${Math.round(s / 86400)} days ago`;
}
