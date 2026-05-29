# Third-party notices

SqueezeSniffer is licensed under **GPL-3.0-or-later** (see [`LICENSE`](LICENSE)). It includes and
links the third-party components below, each under its own license. All are permissive
(MIT and/or Apache-2.0) and compatible with GPLv3.

## Ported source code

`src/pak.rs` (the Unreal `.pak` index reader) is derived from **trumank/repak**
(<https://github.com/trumank/repak>), dual-licensed MIT OR Apache-2.0. Its MIT notice:

```
MIT License

Copyright 2024 Truman Kilen, spuds

Permission is hereby granted, free of charge, to any person obtaining a copy
of this software and associated documentation files (the "Software"), to deal
in the Software without restriction, including without limitation the rights
to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
copies of the Software, and to permit persons to whom the Software is
furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all
copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
SOFTWARE.
```

## Linked dependencies

Built with these crates (each permissive — MIT and/or Apache-2.0):

| Crate | License |
| --- | --- |
| eframe / egui | MIT OR Apache-2.0 |
| zip | MIT |
| rfd | MIT |
| image | MIT OR Apache-2.0 |
| serde / serde_json | MIT OR Apache-2.0 |
| anyhow | MIT OR Apache-2.0 |
| aes / cipher (RustCrypto) | MIT OR Apache-2.0 |
| base64 | MIT OR Apache-2.0 |
| winresource (build) | MIT OR Apache-2.0 |

The authoritative, full per-crate license texts can be regenerated from the dependency tree with:

```
cargo install cargo-about
cargo about generate about.hbs > THIRD-PARTY-FULL.html
```
