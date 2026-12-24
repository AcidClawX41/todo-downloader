# Todo Downloader v2.0.0

<img width="2000" height="782" alt="Todo Downloader v2.0.0" src="https://raw.githubusercontent.com/AcidClawX41/todo-downloader/main/docs/media/banner-v2.0.0.png" />

A queue that survives anything, a private torrent client, the eMule network
inside the app, eight file hosts with their folders, video quality and audio-only,
and MEGA downloads that wait for their quota by themselves. All of it in Spanish and English, still in a single
executable with nothing else to install.

**Not yet tried in the real world** when this was written, so reports are
welcome: a real MEGA quota running out, macOS, a 1fichier download (it refuses the
servers this was tested on), a Pixeldrain list (single files were tried; no live list
was found), and Kad on the public network. eMule was tried on Windows
with the public network and against a real aMule 2.3.3; Kad, against a private network
of nine real aMule.

## Choose quality, audio only and folder before downloading

*Add links* now asks what to keep of each video:

- **A maximum resolution**, MP4 if you need it to open anywhere, or **only the
  sound** as MP3, M4A or Opus. With one video it can list the qualities it
  really has, with their size. A row can still be changed until it starts.
- **The folder**, including the synced cloud folders found on the computer
  (OneDrive, Google Drive, Dropbox…). What goes to one is downloaded elsewhere
  and moved there once complete, so the cloud never uploads a half-done file.
  This works through the cloud's own desktop program, not by signing in to it.
- **YouTube needs a JavaScript engine** to offer every quality. Node and Bun are
  used if present, and Deno can be installed from *Settings*.
- Fixed: a dubbed audio track could win over the original for having a few more
  kbps, and a pasted video was saved as a code with `.mp4` instead of its title
  and real extension.

## File hosts, folders included

- **MediaFire, Google Drive, Dropbox, GoFile, Pixeldrain, Yandex Disk, SendSpace
  and 1fichier**, straight from the app. Copy the link and the LinkGrabber takes it.
- **A shared folder becomes one row per file**, with real names, in its subfolders.
- **Pausing for hours no longer breaks them.** Direct links expire; the queue keeps
  the page and asks for a fresh one before carrying on.
- Google Docs, Sheets and Slides come as `.docx`, `.xlsx` and `.pptx`.
- A deleted link says so, and a web page is never saved as if it were your file.
- 1fichier goes one at a time, as it asks of free users.

Left out on purpose: Workupload and Buzzheavier, which ask for proof that you are
human, and anything behind a password, a captcha or a paid account.

## MEGA waits for its quota, and an optional proxy

- **Links to one folder inside a shared folder** (`/folder/…#…/folder/…`) now download
  just that folder. They used to fail.
- **Very large shares** (over some 23,000 items) and those **shared in parts** open
  too: they gave an error, or codes instead of names.
- Copying a MEGA link is enough: the LinkGrabber did not notice them.

- When MEGA says your connection's free data has run out, its downloads **wait
  for the time it states and carry on where they were**, without holding a
  download slot. The list says when, with a button to retry now.
- *Settings → Network* has an optional **HTTP or SOCKS5 proxy** with a test
  button that shows the address sites will see. Only you switch it on. It covers
  the app's own requests, yt-dlp and gallery-dl, and site names are resolved by
  the proxy. An address the app does not understand cannot be switched on, so
  nothing leaves directly while you believe otherwise.

## A complete, private torrent client

- **Seeders and leechers, one by one**: country and flag, address, program, how
  much each has, and what it sends you and gets from you.
- **Choose files** before starting, and change your mind on the way.
- **VPN only**: pick your VPN's connection, and if it drops the torrents are cut
  and carry on when it is back. Windows checks it about once a second.
- **SOCKS5 without leaks**: DHT, UDP trackers and incoming connections are off
  while it is on, because they would go around it.
- DHT, trackers, local network, incoming connections, UPnP and port, each with
  its switch; a blocklist; and what to do once complete: keep sharing, share up
  to a ratio, or stop.
- Speed limits apply at once. Removing can delete the files too.
- Other people and trackers see the program as **Todo Downloader 2.0.0**, as on
  eMule. It is the program's name, never yours. A private tracker that only admits
  listed programs may refuse it.
- Fixed: opening a `.torrent` with the app already running did nothing.

It does not have protocol encryption, which some providers that slow torrents
down would need.

## eMule, inside the app

A new **eMule** tab searches the eD2k network and downloads from it, with no
eMule or aMule installed. The client was written for this app, in Rust.

- **Search** asks the busiest servers at once and lists size, seeders, leechers
  and total. A server that does not tell them apart shows "—", and "+" means it only
  told some of them apart. It warns about files that run when opened, and removes from
  names the characters used to hide an extension.
- **Download** from several people at once, checking every 9.28 MB part against
  its MD4 before trusting it, resuming after a restart, and sharing back.
- High and low ID are explained in plain words, and so is your place in each
  queue. The people table shows country and flag, as in Torrent.
- It follows the VPN and proxy chosen in Torrent.
- `ed2k://` links pasted in *Add links* go there too, as `magnet:` go to Torrent.

- **Kad**, the network without servers: it finds people no server knows, searches by
  name too, and keeps working if the servers go down. Your files are announced there
  if your port is open. It is off with a proxy, which it would bypass, and has its
  own switch.
- It asks each person and each server **no more often than they allow**, so that
  nobody bans you for insisting.

It has no protocol encryption, AICH or compression. Kad is only asked: the app does
not route for others, nor reach people behind a closed port through it.

## Countries are real, or they are not shown

The country comes from who each address is registered to, looked up in a table
inside the app: nobody is asked, and nothing is made up. An address that is not
in it shows "—", and behind a VPN what you see is the VPN's country. The table is
as recent as the version you use. Data: [Number Resource
Organization](https://www.nro.net/), CC BY 4.0, through
[ip-location-db](https://github.com/sapics/ip-location-db). Flags:
[flag-icons](https://github.com/lipis/flag-icons), MIT.

## Control of the queue

- **A speed limit for the whole queue.** Exact for the app's own downloads and
  MEGA; approximate for yt-dlp and gallery-dl, which are separate programs.
  Torrent and eMule have their own.
- **A schedule**: download only between two times, or more slowly the rest of
  the day. What it cuts carries on by itself where it was. The app has to be open.
- **This one first**, up and down. Free slots now follow the order of the list.
- **"You already downloaded this"**, with a button to do it again. A fingerprint
  of each link is kept, not the link; it can be emptied and turned off.
- **A system notification** when the queue ends and the window is not in view.
- **Unzip on completion**, off by default. A ZIP that tries to write outside its
  folder or expands beyond reason is refused.

## Safer

- **Keys move to the system keyring**: Credential Manager on Windows, Keychain on
  macOS, GNOME Keyring or KWallet on Linux. It covers the Hugging Face token, the
  booru keys and the V2PH session. They are copied, read back, and only then
  removed from the settings. Without a keyring they stay where they were, and
  *Settings* says so. **If you go back to an older version, it will ask for them
  again.** The proxy's password stays in the settings.
- **yt-dlp, FFmpeg, Deno and gallery-dl are checked** against the SHA-256 their
  project or GitHub publishes, and not installed if it differs. An update only
  replaces a working engine once the new one runs.
- The settings folder can only be read by your user on Linux and macOS.

## New icon and a Night theme

A diamond arrow with a lightning bolt around it. The new **Night** theme,
near-black and violet, has its own version, in the menu, the window and the
taskbar. The `.exe` file and its shortcuts keep the red one.

## Lists on glass

With a background image, the eMule results and the eMule and Torrent downloads sit
on frosted glass, and so do the page titles: the picture shows through, blurred, and the text stays readable.
Korean file names no longer show as empty boxes, long names no longer push the
buttons out of the window, and the panels that unfold have a background of their own.

The booru gallery now fills the window, with larger thumbnails that show each
picture whole instead of squashed into a square.

When Instagram accepts the query but gives no posts, the application now asks it
why, and says whether the profile is private, empty or not being shown to you.

## Notices

- **A new version**: the app asks GitHub at most once a day and only tells you; it
  installs nothing. GitHub sees your address, as in any visit. *Settings* turns
  it off.
- An expired link says so and what to do, instead of a bare `HTTP 403`.
- V2PH tells a Cloudflare check from a block for going too fast.

## The queue survives closing the app

Until now the queue lived in memory: closing the app, or a crash, lost it. It is
now saved as it changes, so it also survives a crash, a kill or a power cut.

- On opening, everything pending is back in order. What was downloading comes
  back **paused**; *Settings → Downloads* has a switch to carry on by itself.
  Finished downloads are not kept.
- Half-done downloads continue where they stopped, single or multi-connection,
  **in the folder they started in** even if the setting changed meanwhile.
- **Before continuing, the app checks the server still has the same file**
  (size, `ETag`, `Last-Modified`). If it changed, it is downloaded whole, instead
  of joining halves of two different files.
- Torrents come back too, paused unless that switch is on, without checking
  again everything already downloaded. Adding one that is already listed resumes
  it instead of showing it twice.
- Closing the window now stops yt-dlp and gallery-dl. They used to keep running
  on their own.
- A second window says the first one owns the queue and leaves it alone. A
  damaged queue file is set aside, not deleted, and the app says where.
- The file (`cola.db`, in the app's data folder) can hold download cookies and
  MEGA links with their key: on Linux and macOS only your user can read it.

Three faults found on the way, all able to leave a broken file that looked fine:
a multi-connection download closed in its first two seconds left a full-size
file of zeros; its progress could be recorded before the data reached the disk;
and leftovers of a deleted partial file could be applied to the next one.

## E-Hentai galleries in the Profile grid

Paste a gallery (`e-hentai.org/g/<id>/<token>/`) into **Profile**: every page of
it is read into one grid, with thumbnails, original file names, resolution and
size. Tick the photos you want and queue them. No torrent involved.

- **Paste a single photo** (`e-hentai.org/s/…`) and its gallery opens with that
  photo ticked. Pasted into Downloads, just that photo is fetched.
- **Originals need your account.** The site shows a reduced copy, 1280 px wide
  at most, and puts the original behind *Download original*, which redirects
  visitors to the sign-in page (measured: 1280×854 and 67 KB shown, 7952×5304
  and 12.24 MB original). With your e-hentai.org session (browser cookies or a
  `cookies.txt`) the app downloads the original; without it, the copy the site
  shows, saved with its width in the name (`008_photo_1280px.webp`) so it cannot
  pass for the original. Photos that are already small have no such split.
  Some photos measure the same in both versions and only differ in compression
  (938×1250: 114.6 KB shown, 621 KB original), so notices give the size too.
  Checked with a real account on Windows.
- What is queued is the photo's page, which does not expire; the image link,
  which does, is resolved when its turn comes. If the volunteer server behind it
  does not answer, another one is asked for.
- **One page per second**, across the whole application: the site blocks
  addresses for excessive page loads. Resolution is only asked for the photos in
  view. A used-up image quota, a temporary block and a content warning are each
  told apart and explained.
- Galleries the site tags as sexualising minors are neither listed nor
  downloaded.

ExHentai is not covered.

## Corrections to v2.0.0

Same version, files replaced. If you downloaded v2.0.0 before this section was
here, download it again: the app will not tell you, because the number is the same.

- **Torrents no longer get stuck at 99 %.** Pausing while a piece was being checked
  could lose it for good, and just as one was finished, leave its file below 100 %. Speed shows from the start, the percentage has a decimal
  and countries are no longer cut in half.
- **A finished torrent can be opened right away.** On Windows the app kept the file
  locked for as long as the torrent was on the list, so other programs could not
  open it, and deleting it from Explorer did not free the space. Now it is free
  once complete, and also while paused.
- **Torrents say what went wrong.** A file deleted from outside is reported instead
  of being silently downloaded again, a full disk is announced before starting and
  explained if it happens, and after an error there is a button to go on.
- **Opening the port on the router (UPnP) works on far more routers**, including
  PPPoE lines and newer ones, for TCP and UDP, and the app now tells you what the
  router answered. With "Only with this VPN" set it is not asked.
- **New Disk tab: what takes up the space.** A list, a map, the biggest files (hidden
  ones too) and the total by type, for a drive or a folder. What you tick goes to the
  Recycle Bin; Windows, installed programs and your main folders are protected. On
  Windows, a deep scan reads the drive's index and sees what is normally out of reach.
  It also tells apart the space of files already deleted that a program still holds,
  and offers the full restart that frees it. What cannot be ticked opens the place
  where it is really removed, such as *Settings → Apps*.
- **Torrents are not lost any more**: not with a full disk, not when adding several at
  once, and not when their external drive is unplugged. Closing halfway no longer
  downloads the last part again, very low speed limits work, and names Windows does
  not allow are adapted. New: copy the magnet link, and add several `.torrent` files
  at once or by dropping them on the window.
- **eMule** can carry on after an error or a sudden close at the very end, and does not
  forget what it had when its drive is missing.
- **Two downloads with the same name no longer write to the same file**, and a file that
  changes on the server halfway is not mixed with the old one. An error page is no
  longer saved as if it were the file.
- **Tokens and cookies stay with the site they belong to**: with several connections per
  file they were also sent to the server it redirected to.
- **The queue waits for as long as the server asks** (`Retry-After`), copes with sites that
  allow fewer connections, and says in plain words that the disk is full. A speed limit
  written as "2 MB/s" is understood.
- **Everything fits in the smallest window**: nothing overlaps, the tables shrink with it
  and long names end in dots instead of hiding buttons. Icons are no longer crooked.
- **A download that keeps advancing is not given up.** Three cuts of the line ended
  it in error, even with hundreds of megabytes gained each time. Now only attempts
  that gain nothing count (direct links, MEGA, file hosts, Kemono).
- **Pause answers at once**, also when the server goes silent, between retries and
  while a MEGA folder is being listed.
- **Minimised, the app keeps working**: it saves the queue, follows the schedule and
  tells you when it has finished. On Windows it can also be closed from the taskbar
  while minimised.
- **Long sessions**: eMule no longer remembers old connections for ever, and
  thumbnails keep appearing after the first 512 rows of the queue.
- **Danbooru originals download again.** They all ended in *HTTP 403*: the site asks
  programs to say their name, and only the search and the thumbnails did.
- **Boorus**: the grid and its button stay in place while things download, a new
  search starts at page 1, and an empty page lets you go back.
- **MEGA**: two links to files with the same name no longer overwrite each other,
  and a finished ZIP is extracted once. A 1fichier waiting its turn no longer holds
  up the rest of the queue.
- **Capture scripts** (copy them again from *Capture*): large profiles are sent in
  parts instead of being lost in silence. TikTok brings the first page, 1080p and
  photo posts. Douyin brings the best quality, live photos and no longer runs for
  ever. A saved Threads JSON keeps the sound of its videos.
- **Apple Silicon is back.** Its file is added a little after the others. It was opened
  on a real Apple Silicon Mac, where the program's own tests pass too; downloading
  there has not been tried by hand.
- **BiliBili** photo posts and articles, Douyin links with `modal_id` and the short
  share links of Douyin and TikTok go to the engine that understands them.
