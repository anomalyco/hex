# Permissions on a Mac

What Hex asks macOS for, why, and what to click. Served at
https://anoma.ly/hex/docs/mac-permissions.

## What you need

Both are in **System Settings › Privacy & Security**.

| Permission | Why Hex needs it |
| --- | --- |
| Microphone | To hear you. |
| Permission to control other apps | To paste your words into the app you're in, by pressing ⌘V for you. |

macOS has renamed the second one twice:

| Your macOS | Its name in Privacy & Security |
| --- | --- |
| 26 and earlier | Accessibility |
| 27.0 to 27.2 | Device Control and Data Access |
| 27.3 and later | System & App Protection Override, with Accessibility as a separate list |

Up to macOS 27.2, that one permission also lets Hex notice your shortcut and
read what is in front, described under [Accessibility](#accessibility).

## macOS 27.3 and later

### System & App Protection Override

Hex needs this to paste. Setup doesn't finish without it.

1. Open **System Settings › Privacy & Security › System & App Protection
   Override**. Hex's setup takes you there.
2. Click the Privacy & Security notification, or add Hex with **+**.
3. When macOS asks how much Hex may control, choose to bypass system
   protections rather than **Choose Apps**.
4. Confirm the actions macOS lists, then allow the permission.
5. If Hex offers **Restart Hex**, click it. Hex may not see the change until it
   restarts.

[Apple's guide](https://support.apple.com/en-us/149699) describes the same
screens. The wording on your Mac can differ a little.

#### What are the five items?

They aren't five Hex settings. Apple's guide says to confirm each action an app
with this permission will be able to take, and lists five:

- Read, change, delete, and export all your data
- View hidden and recently deleted photos
- Browse as you on websites
- Control your Mac, apps, and settings
- Monitor everything you do

The list describes what macOS would allow, not what Hex does. Hex uses this
permission to press keys for you, such as ⌘V to paste. Dictation doesn't need
your photos, and Hex doesn't browse websites as you.

#### Can I use Choose Apps instead?

Not yet. **Choose Apps** limits Hex to the apps you pick, but people who tried
it report that Hex's setup doesn't finish.
[Issue #4233](https://github.com/anomalyco/hex/issues/4233) follows this.

If you already picked **Choose Apps**, remove Hex from the list and add it again
with the steps above.

### Accessibility

Hex also asks macOS for Accessibility access. It uses it to:

- notice your shortcut while another app is in front
- read the window title or web page in front, so Output can run different steps
  there
- read text near your cursor, for Labs features such as Smart spacing and
  Rewrite reads nearby text, which are off until you turn them on

If macOS asks you to allow Hex, or Hex is in the **Accessibility** list, turn it
on. On macOS 27.3 that list shows only apps with an Accessibility designation,
such as screen readers, and has no button to add others, so Hex may not appear
there. If it doesn't, there is nothing to switch on.

## macOS 27.2 and earlier

Open the list named in the table above and switch on Hex. If Hex isn't in the
list, drag it in from the guide Hex shows beside System Settings.

## Only for some features

You can leave these off if you only dictate.

| Permission | What uses it |
| --- | --- |
| Screen & System Audio Recording | Meetings, to record the other people on a call. Annotate and screenshots, to capture your screen. |
| Calendars | Meetings, to remind you before a meeting and title its recording. |
| Automation | Reading which page your browser shows, and pausing media while you dictate. |

## Taking access away

On macOS 27.3, select Hex in the list and click **−**. On earlier versions,
switch it off. Hex can't paste until you allow it again.
