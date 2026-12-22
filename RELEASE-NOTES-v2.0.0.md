# Todo Downloader v2.0.0 (in progress)

Not released. Changes land here as they are finished.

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
