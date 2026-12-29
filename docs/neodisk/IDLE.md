# When NeoDisk draws

It draws on input, when background work wakes it (`src/wake.rs`), and on timed
frames only while something moves (`src/repaint.rs`). Nothing is drawn while
the window is unmapped, fully covered or minimised; the X server's redraw
brings it back. With a compositor a covered window is not reported as covered.

What the old 500 ms tick used to pick up, and what picks it up now:

| Change | Now |
|---|---|
| local scan finished | woken by the scan thread |
| one folder scanned again | woken by `rescan_dir` |
| remote / demo scan finished or failed | woken by its thread, `Progress::fail` |
| deletion finished | woken by the delete thread |
| duplicate search / removal finished | woken by its thread |
| small files listed | woken by the listing thread |
| file-system watcher refresh (not on Linux) | woken by the refresh thread |
| disk plugged, removed, or free space changed | `disks::watch`, every 5 s, wakes only on a difference |
| chart layout held back by its 30 ms throttle | asks for one frame |
| dialog and context menu fading in | ask for frames until done |
| collect basket bouncing | counts as motion |

With `NEODISK_ISOLATED=0` (not possible on Linux) the slow tick stays, for the
watcher, sponsors and command-line socket.

Stripes on collected items (and behind a dialog) move for 3 s after the last
input, then stand still.

Targets: untouched < 3 % of a core at 1024x800
and 2560x1440, with and without items collected; unmapped < 1 %; after mapping
it again the window is complete; scan, delete and duplicate results appear
without touching the mouse; on the home screen a new mount appears within 5 s.

Settings hides what does nothing when isolated: watch for changes, the two
update switches and the update button, both sponsor switches and the line
about what the sponsor feature knows.
