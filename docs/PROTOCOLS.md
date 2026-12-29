# koga protocol registry

| ID | Sequence | Family | Status | Specification | Tests | Limitations |
|----|----------|--------|--------|---------------|-------|-------------|
| BEL | `0x07` | C0 | implemented | ECMA-48 | 1 | — |
| BS | `0x08` | C0 | implemented | ECMA-48 | 1 | — |
| HT | `0x09` | C0 | implemented | ECMA-48 | 1 | — |
| LF | `0x0A` | C0 | implemented | ECMA-48 | 1 | — |
| VT | `0x0B` | C0 | implemented | ECMA-48 | 1 | — |
| FF | `0x0C` | C0 | implemented | ECMA-48 | 1 | — |
| CR | `0x0D` | C0 | implemented | ECMA-48 | 1 | — |
| SO | `0x0E` | C0 | implemented | ECMA-48 | 1 | — |
| SI | `0x0F` | C0 | implemented | ECMA-48 | 1 | — |
| CAN | `0x18` | C0 | implemented | ECMA-48 | 1 | — |
| SUB | `0x1A` | C0 | implemented | ECMA-48 | 1 | — |
| IND | `ESC D / 0x84` | C1 | implemented | ECMA-48 | 1 | — |
| NEL | `ESC E / 0x85` | C1 | implemented | ECMA-48 | 1 | — |
| HTS | `ESC H / 0x88` | C1 | implemented | ECMA-48 | 1 | — |
| RI | `ESC M / 0x8D` | C1 | implemented | ECMA-48 | 1 | — |
| SS2 | `ESC N / 0x8E` | C1 | implemented | ECMA-48 | 1 | — |
| SS3 | `ESC O / 0x8F` | C1 | implemented | ECMA-48 | 1 | — |
| DECSC | `ESC 7` | ESC | implemented | VT510 | 1 | — |
| DECRC | `ESC 8` | ESC | implemented | VT510 | 1 | — |
| DECPAM | `ESC =` | ESC | implemented | VT510 | 1 | — |
| DECPNM | `ESC >` | ESC | implemented | VT510 | 1 | — |
| RIS | `ESC c` | ESC | implemented | ECMA-48 | 1 | — |
| DECALN | `ESC # 8` | ESC | implemented | VT510 | 1 | — |
| G0-G3 designation | `ESC ( ) * + X` | ESC | implemented | ECMA-48/VT510 | 1 | Only ASCII, UK, DEC Special Graphics, DEC Supplemental designated |
| CUU | `CSI n A` | CSI | implemented | ECMA-48 | 1 | — |
| CUD | `CSI n B` | CSI | implemented | ECMA-48 | 1 | — |
| CUF | `CSI n C` | CSI | implemented | ECMA-48 | 1 | — |
| CUB | `CSI n D` | CSI | implemented | ECMA-48 | 1 | — |
| CNL | `CSI n E` | CSI | implemented | ECMA-48 | 1 | — |
| CPL | `CSI n F` | CSI | implemented | ECMA-48 | 1 | — |
| CHA | `CSI n G` | CSI | implemented | ECMA-48 | 1 | — |
| CUP | `CSI r ; c H` | CSI | implemented | ECMA-48 | 1 | — |
| HVP | `CSI r ; c f` | CSI | implemented | ECMA-48 | 1 | — |
| CHT | `CSI n I` | CSI | implemented | ECMA-48 | 1 | — |
| ED | `CSI n J` | CSI | implemented | ECMA-48 | 1 | — |
| EL | `CSI n K` | CSI | implemented | ECMA-48 | 1 | — |
| IL | `CSI n L` | CSI | implemented | ECMA-48 | 1 | — |
| DL | `CSI n M` | CSI | implemented | ECMA-48 | 1 | — |
| DCH | `CSI n P` | CSI | implemented | ECMA-48 | 1 | — |
| SU | `CSI n S` | CSI | implemented | ECMA-48 | 1 | — |
| SD | `CSI n T` | CSI | implemented | ECMA-48 | 1 | — |
| ECH | `CSI n X` | CSI | implemented | ECMA-48 | 1 | — |
| CBT | `CSI n Z` | CSI | implemented | ECMA-48 | 1 | — |
| REP | `CSI n b` | CSI | implemented | ECMA-48 | 1 | — |
| DA1 | `CSI c / CSI 0 c` | CSI | implemented | VT510 | 1 | Advertises VT220 class with features 6,22 only |
| VPA | `CSI n d` | CSI | implemented | ECMA-48 | 1 | — |
| TBC | `CSI n g` | CSI | implemented | ECMA-48 | 1 | — |
| SM | `CSI n h` | CSI | implemented | ECMA-48 | 1 | — |
| RM | `CSI n l` | CSI | implemented | ECMA-48 | 1 | — |
| SGR | `CSI n m` | CSI | implemented | ECMA-48/ITU T.416 | 3 | — |
| DSR | `CSI n n` | CSI | implemented | ECMA-48 | 3 | — |
| DECXCPR | `CSI ? 6 n → CSI ? r ; c R` | CSI | implemented | VT510/xterm | 5 | Origin-relative like xterm; emits kitty's two-parameter form while xterm appends a page parameter |
| DECSTBM | `CSI t ; b r` | CSI | implemented | VT510 | 1 | — |
| ICH | `CSI n @` | CSI | implemented | ECMA-48 | 1 | — |
| DECSCUSR | `CSI n SP q` | CSI | implemented | VT520/xterm | 1 | — |
| DECSCA | `CSI n " q` | CSI | implemented | VT520 | 1 | — |
| DECSTR | `CSI ! p` | CSI | implemented | VT510 | 1 | — |
| WINOPS-18 | `CSI 18 t` | CSI | implemented | xterm | 1 | Other window ops ignored by design (no remote window control) |
| DECCKM | `CSI ? 1 h/l` | CSI | implemented | VT510 | 1 | — |
| DECANM | `CSI ? 2 h/l` | CSI | partial | VT510 | 1 | VT52 mode not emulated; flag tracked only |
| DECCOLM | `CSI ? 3 h/l` | CSI | partial | VT510 | 1 | Flag + screen clear; actual window resize is app-layer |
| DECSCNM | `CSI ? 5 h/l` | CSI | implemented | VT510 | 1 | — |
| DECOM | `CSI ? 6 h/l` | CSI | implemented | VT510 | 1 | — |
| DECAWM | `CSI ? 7 h/l` | CSI | implemented | VT510 | 2 | — |
| DECARM | `CSI ? 8 h/l` | CSI | implemented | VT510 | 1 | OS handles repeat; flag tracked |
| DECTCEM | `CSI ? 25 h/l` | CSI | implemented | VT510 | 1 | — |
| DECKPAM-MODE | `CSI ? 66 h/l` | CSI | implemented | VT510 | 1 | — |
| DECLRMM | `CSI ? 69 h/l` | CSI | not-implemented | VT520 | 0 | DECSLRM/DECLRMM margins not implemented; DECRQM answers 'not recognized' |
| DECSED | `CSI ? n J` | CSI | implemented | VT520 | 1 | — |
| DECSEL | `CSI ? n K` | CSI | implemented | VT520 | 1 | — |
| ALT-1047 | `CSI ? 1047 h/l` | CSI | implemented | xterm | 1 | — |
| ALT-1048 | `CSI ? 1048 h/l` | CSI | implemented | xterm | 1 | — |
| ALT-1049 | `CSI ? 1049 h/l` | CSI | implemented | xterm | 6 | Normal enter homes in koga/kitty but carries in xterm; cross-mode 1047→1049 enter clears and carries, and exit homes when no primary cursor was saved |
| BRACKETED-PASTE | `CSI ? 2004 h/l` | CSI | implemented | xterm | 1 | Mode tracked; paste framing is app-layer |
| FOCUS-REPORTING | `CSI ? 1004 h/l` | CSI | implemented | xterm | 1 | Mode tracked; events are app-layer |
| MOUSE-X10 | `CSI ? 9 h/l` | CSI | implemented | xterm | 2 | Back/forward/other buttons are not reported |
| MOUSE-NORMAL | `CSI ? 1000 h/l` | CSI | implemented | xterm | 1 | Back/forward/other buttons are not reported |
| MOUSE-BUTTON | `CSI ? 1002 h/l` | CSI | implemented | xterm | 3 | Back/forward/other buttons are not reported |
| MOUSE-ANY | `CSI ? 1003 h/l` | CSI | implemented | xterm | 1 | Back/forward/other buttons are not reported |
| MOUSE-SGR | `CSI ? 1006 h/l` | CSI | implemented | xterm | 2 | Back/forward/other buttons are not reported |
| MOUSE-URXVT | `CSI ? 1015 h/l` | CSI | implemented | rxvt | 2 | Back/forward/other buttons are not reported |
| MOUSE-SGR-PIXELS | `CSI ? 1016 h/l` | CSI | partial | xterm | 1 | GUI supplies cell coordinates, not physical pixels; back/forward/other buttons unsupported |
| SYNC-OUTPUT | `CSI ? 2026 h/l` | CSI | partial | xterm | 1 | Mode tracked; frame coalescing is renderer-layer |
| DECRQM | `CSI ? n $ p` | CSI | implemented | VT510 | 3 | — |
| DECRPM | `CSI ? n ; v $ y` | CSI | implemented | VT510 | 1 | — |
| OSC-0/1/2 | `OSC 0/1/2 ; s ST` | OSC | implemented | xterm | 1 | — |
| OSC-4 | `OSC 4 ; i ; spec ST` | OSC | implemented | xterm | 1 | — |
| OSC-7 | `OSC 7 ; uri ST` | OSC | implemented | xterm | 1 | — |
| OSC-8 | `OSC 8 ; params ; uri ST` | OSC | partial | xterm | 2 | URIs are stored per cell, but GUI opening is not wired and allow_hyperlinks is unused |
| OSC-9 | `OSC 9 ; msg ST` | OSC | partial | xterm | 1 | Surfaced as AppEvent::Notify; display is app-layer |
| OSC-10/11/12 | `OSC 10/11/12 ; spec ST` | OSC | implemented | xterm | 1 | — |
| OSC-52 | `OSC 52 ; sel ; data ST` | OSC | partial | xterm | 2 | GUI policy is enforced, but requested selections are ignored and read replies hardcode clipboard selection c |
| OSC-104/110/111/112 | `OSC 104 ; i ST` | OSC | implemented | xterm | 1 | — |
| OSC-133 | `OSC 133 ; X ST` | OSC | implemented | FinalTerm spec | 1 | Markers stored per line; semantic use is renderer-layer |
| OSC-633 | `OSC 633 ; X ST` | OSC | implemented | VS Code spec | 1 | — |
| OSC-777 | `OSC 777 ; msg ST` | OSC | partial | rxvt | 1 | Surfaced as AppEvent::Notify |
| OSC-1337 | `OSC 1337 ; File=... ST` | OSC | partial | iTerm2 | 2 | inline=1 PNG/JPEG displayed; downloads (inline=0) not implemented; multipart and % sizes unsupported |
| DECRQSS | `DCS $ q ... ST` | DCS | partial | VT510 | 1 | Only 'r' and 'm' answered; others get DCS 0 $ r (invalid) |
| XTGETTCAP | `DCS + q hex ST` | DCS | implemented | xterm | 1 | Unknown caps answered with empty value |
| SIXEL | `DCS ... q ... ST` | DCS | partial | SIXEL spec | 2 | Raster attributes, color registers, repeats, bands displayed and advertised in DA1 (GUI builds); cursor does not advance past the image (v1); macros unsupported |
| KITTY-GRAPHICS | `APC G ... ST` | APC | partial | Kitty spec | 3 | Direct transmission (PNG/RGB/RGBA), chunked, placement, delete all/visible/cursor, error responses; file/shared-memory mediums refused; unicode placeholders, animation, frames unsupported |
| DA2 | `CSI > c` | CSI | implemented | xterm | 1 | — |
| DA3 | `CSI = c` | CSI | not-implemented | xterm | 0 | Deliberately not answered rather than answered wrongly |
| MODIFY-OTHERKEYS | `CSI > 4 ; m` | CSI | partial | xterm | 2 | Mode persists across reads; level is capped at 2 and higher levels are unsupported |
| KITTY-KEYBOARD | `CSI ? u / CSI > n u` | CSI | partial | Kitty spec | 2 | Encoder supports subsets, but negotiation is not persisted; query and GUI use flags=0 |
| CSI-U | `CSI number ; mods u` | CSI | partial | xterm | 1 | Encoder exists, but no mode negotiation; GUI currently passes csi_u=false |
| APC | `ESC _ ... ST` | APC | implemented | ECMA-48 | 1 | Consumed and ignored unless a handler exists |
| PM | `ESC ^ ... ST` | PM | implemented | ECMA-48 | 1 | Consumed and ignored |
| SOS | `ESC X ... ST` | SOS | implemented | ECMA-48 | 1 | Consumed and ignored |

