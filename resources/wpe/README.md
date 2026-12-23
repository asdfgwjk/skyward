# WPE launcher download bridge

The pinned PD2031 WPE launcher binary has no handler for WebKit's
`download-started` signal, and its source is not carried in this tree.  The
recovery image therefore adds `libskyward_wpe_download.so` and preloads it
into the launcher.  The library interposes the launcher's WebKit calls,
attaches the network session's download signal, chooses a unique destination
under `SKYWARD_DOWNLOAD_DIR`, and writes download events to the launcher's
event FIFO.

The protocol is documented at the top of `crates/skyward/src/wpe_browser.rs`:

- events on `WPE_EVENT_FIFO`:
  `DOWNLOAD\t<id>\t<state>\t<percent>\t<total_kib>\t<got_kib>\t<name>\t<path>\t<error>`
- commands on `WPE_DOWNLOAD_CMD_FIFO`:
  `DOWNLOAD_CANCEL\t<id>`

Rebuild the library after changing its source:

```sh
resources/wpe/build.sh
```
