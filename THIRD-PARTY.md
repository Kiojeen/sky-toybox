# Third-party work in Sky Toybox

| What | Used for | Licence |
| :-- | :-- | :-- |
| IBM Plex Sans | Text of the interface | SIL Open Font License 1.1, [text](crates/ui/assets/fonts/OFL-IBMPlexSans.txt) |
| Bravura by Steinberg, the outlines of a few symbols of it | Clefs, note heads, rests and other marks of staff notation | SIL Open Font License 1.1, [text](crates/music/assets/OFL-Bravura.txt) |
| JetBrains Mono | Numbers and code in the interface | SIL Open Font License 1.1, [text](crates/ui/assets/fonts/OFL-JetBrainsMono.txt) |
| OpenH264 by Cisco, built from source by `openh264-sys2` | H.264 video | BSD 2-Clause |
| `rusty_aac` | AAC sound in videos | Apache 2.0 |
| `lewton` | Reading Ogg Vorbis | MIT or Apache 2.0 |
| `nanomp3` | Reading MP3 | MIT or Apache 2.0 |
| `jpeg-encoder` | Pictures sent to AI agents | MIT or Apache 2.0, and IJG |
| `midir` | MIDI keyboards | MIT |
| `ureq`, `rustls`, `ring` | The maker's picture in About, over an encrypted connection | MIT, Apache 2.0, ISC |
| The GitHub mark in `assets/github.svg`, redrawn from the Octicons mark | The picture in About while the maker's own is not there | MIT (Octicons). GitHub and its mark belong to GitHub, Inc. |
| `webpki-roots`, the certificate authorities Mozilla trusts | Checking the servers' certificates | CDLA-Permissive 2.0 |
| `jni`, `android-activity` | Talking to Android | MIT or Apache 2.0 |
| `objc2` with its framework crates, `block2`, `dispatch2` | Talking to iPhone and iPad | MIT, Zlib or Apache 2.0 |
| LLVM's C++ library, in the Android download | The video encoder needs it there | Apache 2.0 with LLVM exceptions |
| egui, wgpu and the other Rust crates | Interface, graphics and the rest | MIT, Apache 2.0, BSD, Zlib, ISC or similar |

Every crate with its version is in `Cargo.lock`; `cargo metadata` prints the licence of each.
Downloads have all the texts in `LICENCES.txt`, gathered by `packaging/licences.py`.

OpenH264 is built from source here. Cisco pays the H.264 patent fees only for the binaries it hands
out itself, so anyone who distributes this app commercially has to look into those fees. The
licence of this app does not allow commercial use in any case.
