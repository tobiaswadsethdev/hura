# Your hura cloud account

A hura cloud account keeps your **trackers**: the GitHub, Azure DevOps, Jira
and Fizzy connections behind the tickets and pull requests in both apps. It
keeps their tokens, encrypted, reads them on a timer, and tells every device
signed in to it when something changes. See [tickets.md](tickets.md).

Nothing else needs it. Servers, sessions, pairing, and the notifications a
server sends a phone all work signed out; a device that is signed out simply
has no trackers.

The hosted service is at `https://api.gethura.app`. Running one of your own is
[cloud.md](cloud.md).

## Signing in

On the phone it is the **Account** tab; on the desktop, **Settings ›
Account**. There are two ways in, and either makes the account the first time:

* **An emailed code.** Give your address, and a six-digit code is sent to it.
  It works for ten minutes, once, and five wrong tries spend it. Another can
  be sent after a minute.
* **Sign in with Apple.** On the phone it is Apple's own sheet; on the desktop
  it opens in the browser, and the app carries on once you finish there. An
  Apple ID signs in to the account it used before, or to one whose verified
  address it shares, so an Apple ID and an emailed code for the same address
  are the same account. An address Apple hides behind its relay is never
  matched that way.

## Devices

Signed in, the account lists every device signed in to it, with when each was
last seen. Any but the one you are on can be signed out from there: a swipe
on the phone, the button beside it on the desktop.

**Sign Out** signs out the device you are on. It stops showing your trackers;
the account keeps them for your other devices and for when you sign in again.

## Free and Pro

| | Free | Pro |
| --- | --- | --- |
| Trackers | 1 | no limit |
| Jira filters, across every tracker | 3 | no limit |
| How often your trackers are read | once an hour | every minute |
| A GitHub or Jira webhook saying something changed | waits for the next hourly read | read within seconds |

On Free, adding a second tracker or a fourth filter is refused with
`your plan has room for 1 tracker` (or `3 filters`). Only growing past a limit
is refused: an account that is already over one, after Pro ends, can still
edit and remove what it has.

The plan is shown under your name on the phone and beside **Plan** on the
desktop, with when a subscription renews or ends.

## Buying Pro

Pro is a subscription, bought in either app. An account is on Pro while
either kind is live.

* **On the iPhone**, through the App Store: **Upgrade** on the Account tab,
  paid through your Apple Account. The subscription belongs to the hura cloud
  account that bought it, and is refused for any other. **Restore Purchases**
  asks the App Store for this Apple Account's subscription again, for one
  bought on another device or not yet applied. Change
  or cancel it in the iPhone's Settings, under your Apple Account's
  subscriptions, or with **Manage Subscription** on the Account tab.
* **On the desktop**, by card through Stripe: **Upgrade** under Settings ›
  Account opens Stripe's checkout in the browser. **Manage Subscription** then
  opens Stripe's page for changing the plan or the card, cancelling, and the
  invoices.

Each app says where to manage a subscription bought in the other. When the
App Store cannot take a payment, the plan stays on for Apple's grace period
and the Account tab asks you to update your payment method; on the desktop,
a failed card payment says the same.

hura cloud mails your first address when the account moves onto Pro, and
again when it goes back to Free. Receipts are Apple's or Stripe's own.

## Your data

**Export** saves everything hura cloud keeps about you as a JSON file: the
account, the ways it signs in, its devices, its trackers and what the watcher
last saw on them, with no tokens in it.

**Delete Account** deletes the account, its trackers and their tokens, and
signs out every device, for good. A subscription bought on the iPhone is
Apple's to cancel, not hura's: cancel it in the iPhone's Settings first, or it
goes on renewing. Both apps say so before they delete.


---

[← Documentation](README.md) · [README](../README.md)
