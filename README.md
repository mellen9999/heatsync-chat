# heatsync-chat

twitch, kick and youtube chat in one native window, with [heatsync](https://heatsync.org/?ref=gh) emotes, paints and badges — the heatsync extension's multichat as its own app, no browser. linux (wayland or x11) and windows 10 or newer.

- several channels in one tab, merged or one at a time; feed, whispers and mentions tabs
- your emotes everywhere: heatsync, 7tv, bttv and ffz, animated, with the same emote rules as the site and the extension. save your own on this computer and type them in any channel, no account needed; copy a code to move them, sign in to keep them everywhere
- paints, badges, name colors and themes, the same as on the site
- replies and threads, pins, predictions, subs, raids, cheers, mod actions on twitch and kick
- every language the extension speaks: english until you pick one (`/language`)
- vim keys if you want them (`/vi`), a mouse if you don't
- send with just a twitch or kick login: no heatsync account, the login stays on this computer and your lines go straight to the platform. a heatsync account still adds youtube sending, whispers and dms, emote uploads, your saved emotes on every device, mention rules and settings that follow you

## install

linux, from a release (x86_64 or aarch64, no root):

1. download `heatsync-chat-x86_64-linux.tar.gz` (`aarch64` on arm) from the [releases page](https://github.com/mellen9999/heatsync-chat/releases/latest)
2. in the folder you saved it to:

```sh
tar xf heatsync-chat-x86_64-linux.tar.gz && ./heatsync-chat/install.sh
```

it lands in `~/.local/bin` with a menu entry and an icon. to remove it: `./heatsync-chat/install.sh --uninstall`

optional, each turns on one thing: `wl-clipboard` (wayland) or `xclip` (x11) for copy and paste, `libnotify` for notifications, `zenity` for uploads, `mpv` for video links.

debian 11+, ubuntu 20.04+ (x86_64 or aarch64):

```sh
curl -fLO https://github.com/mellen9999/heatsync-chat/releases/latest/download/heatsync-chat-$(uname -m).deb && sudo apt install ./heatsync-chat-$(uname -m).deb
```

fedora:

```sh
curl -fLO https://github.com/mellen9999/heatsync-chat/releases/latest/download/heatsync-chat-$(uname -m).rpm && sudo dnf install ./heatsync-chat-$(uname -m).rpm
```

opensuse leap 16+:

```sh
curl -fLO https://github.com/mellen9999/heatsync-chat/releases/latest/download/heatsync-chat-$(uname -m).rpm && sudo zypper install --allow-unsigned-rpm ./heatsync-chat-$(uname -m).rpm
```

these are the release's own signed binary with no repository, and the files aren't signed themselves, which is why zypper needs its flag. the install pulls the libraries it needs. remove with `sudo apt remove heatsync-chat`, `sudo dnf remove heatsync-chat` or `sudo zypper remove heatsync-chat`. to update, run the same line again.

windows, 64-bit:

1. download `heatsync-chat-x86_64-windows.exe` from the [releases page](https://github.com/mellen9999/heatsync-chat/releases/latest) into a folder of your own (not program files: it updates itself in place)
2. double-click it. the exe isn't code-signed, so windows shows a blue box, *windows protected your pc* — that's the warning for any unsigned program. click **more info**, then **run anyway**
3. to check the file, its sha256 is in `SHA256SUMS` on the release page; in powershell `Get-FileHash .\heatsync-chat-x86_64-windows.exe` prints yours

to remove it, delete the exe and the `heatsync-chat` folders in `%APPDATA%` and `%LOCALAPPDATA%`.

or with [scoop](https://scoop.sh):

```powershell
scoop bucket add heatsync https://github.com/mellen9999/scoop-heatsync
scoop install heatsync-chat
```

arch:

```sh
paru -S heatsync-chat-bin
```

updates: a yellow `↑` on the tab bar means one is out. the linux installer and the windows exe update in one click; installed through a package manager, the click opens the release page: arch updates with `paru`, a `.deb` or `.rpm` with the same install line again.

## use it

```sh
heatsync-chat                        # your tabs from last time
heatsync-chat forsen kick:xqc        # these channels, one tab each
heatsync-chat "forsen kick:forsen"   # quoted: one tab, both chats merged
```

- `ctrl-t` adds a channel (a twitch name, `kick:name`, `yt:@handle`); `ctrl-l` logs in, with heatsync or with twitch or kick just to send
- `ctrl-,` opens settings; `/theme` picks the look
- `ctrl-f` filters the tab; `tab` completes emotes and names
- `ctrl-p` is your heatsync emotes; `ctrl-b` is who you follow that's live
- the tags left of the box (`[T] [K] [Y]`) show where a merged tab sends: white is on. click one, or `ctrl-n` for the next
- `alt-m` is the menu of the tab you're on
- `alt-o` pops the tab you're on into a window of its own (the tab's edit panel has a `popout` button too); `alt-o` in that window, or closing it, puts the tab back
- a screen reader reads new lines as they come (`/srannounce all`, `mentions` or `off`); every line is a row it can move through
- `/vod <vod link or id> [time]` replays a twitch vod's chat in time over that channel's tab: `space` pauses, `h` `l` seek, `[` `]` change speed, `g` jumps to a time, `o` plays the video (seek it yourself to match), `q` goes back
- `/import` adds the channels you follow on twitch; `/sharelayout` copies your tabs as a link
- `/kickfollows` adds the kick channels the heatsync extension copied (its "copy my kick follows" button): paste the line and press enter. nothing is removed, and the line is never sent to a chat

`f1` shows every key and command.

## privacy

no analytics, no telemetry, no crash reports sent anywhere. your heatsync login goes to heatsync.org only and is never logged or drawn on screen. a twitch or kick login made just to send stays on this computer, readable by you only; heatsync only helps you sign in and renew it, and keeps nothing. with no heatsync account, a line you send files its emote picks with heatsync so other heatsync apps draw them; for the heatsync mark on your name, heatsync keeps your platform id and chat name until 30 days after your last line. `/shareemotes` turns that off: nothing is filed and the line leaves exactly as typed. chat isn't saved to disk bar the last lines that pinged you (so the mentions tab survives a restart), unless you turn on `/chatlogs`, and whispers never are.

[docs/PRIVACY.md](docs/PRIVACY.md) lists every host the app talks to and what it sends, and every file it keeps.

## build it

needs a stable rust (`paru -S rust`, or [rustup](https://rustup.rs) elsewhere), plus `pkg-config` and fontconfig's headers on linux (`libfontconfig-dev` on debian and ubuntu, `fontconfig-devel` on fedora):

```sh
cargo build --release
./target/release/heatsync-chat
```

- `HSC_PARITY_SKIP_OK=1 cargo test --release` runs the tests, including the one that keeps this readme honest (the variable skips the one check that needs the heatsync site's source)
- `--bench` draws without a window and exits 1 if a frame is over budget
- `git config core.hooksPath .githooks` turns on the pre-commit checks

[docs/contract.md](docs/contract.md) has the heatsync api it speaks.

## license

MIT · [trademark](TRADEMARK.md) — not affiliated with twitch, kick, youtube, 7tv, bttv or ffz.

the open-source packages inside carry their own licenses: `heatsync-chat --licenses` prints them, and `THIRD-PARTY-NOTICES.txt` is in every linux archive and package
