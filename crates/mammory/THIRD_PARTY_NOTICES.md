# Third-Party Notices — mammory

This crate is an estate clean-room adaptation of the NatuPy
reduced-order FEM mechanism, made under the OpenOppai
adaptation programme (2027-01-01). The mechanism was studied
from the openoppai Rust port (dual MIT OR Apache-2.0,
(c) 2026 honsunrise, <https://github.com/honsunrise/openoppai>);
the implementation in this crate is the estate's own. The
coefficient data file `data/natupy_coeffs.bin` is carried
verbatim from upstream NatuPy under its MIT licence below —
it is FEM-derived fitted data and is the parity anchor for the
crate's test suite.

## NatuPy

- Source: <https://github.com/mino-minomushi/NatuPy>
- Author: るー (`@ru__ru__ru__ru`)
- License: MIT
- Included assets: Reduced-order FEM coefficients packed without loss into `data/natupy_coeffs.bin` (36 volume × garment-condition sets; sha256 `153984839056ddb71ecfdda5bde68993e3a2442cdb10b655494937b684c12c38`).

```text
MIT License

Copyright (c) 2026 るー (@ru__ru__ru__ru)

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

## OpenOPPAI Physics Lab

- Source: <https://www.nyxyujin.com/>, <https://x.com/NyxYujin>
- Author: NyxYujin
- License: MIT
- Adapted mechanisms: the 2D dual-dome volume-preserving
  spring-damper lab (`src/physics.rs`), the 21-landmark hand
  gesture recognizers (`src/gesture.rs`), and the software lab
  renderer design (`src/render.rs`), as ported through the
  openoppai Rust crate (dual MIT OR Apache-2.0,
  (c) 2026 honsunrise). The implementations in this crate are
  the estate's own clean-room ports of the mechanism, verified
  against the source by the programme's p-stack-2 oracle bundle.

```text
MIT License

Copyright (c) 2026 NyxYujin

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
