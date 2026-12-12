# Front panel controls

It covers four things: the controls as they worked before the remap, three candidate schemes, the recommended scheme, and the firmware steps to reach it.

**Status: scheme A (section 3) is implemented** on both controllers: the ring and push remap, the short/long push rule, knob alternates, the VFO step and LOCK, AF mute, BTN5 = NR, the spatial MULTI cursor and the knob legends. Section 1 describes the mapping before the remap; section 4 marks each step done or open. Code: `main-controller/src/front_panel/config.rs` (ids), `front_panel/knobs.rs` (layers, push classifier), `app/tasks/encoder_task.rs`, `app/tasks/buttons_task.rs`, `front_panel/tasks/cursor.rs`, `front_panel/cursor_fields.rs`; front `ui/widgets.rs` (legends, cursor ring).

The three displays are 240×135 (`front-panel-controller/src/hardware/buffered_display.rs:13-14`). In the code, METER is index 0 (`front-panel-controller/src/main.rs:75`), MAIN is index 1 (`:91`) and SPECTRUM is index 2 (`:82`). The menu draws on MAIN (`front-panel-controller/src/tasks/render_main.rs:65`).

## 0. Hardware check: mismatches for the owner

The brief says the panel has **7 buttons, 3 dual concentric encoders with push, and 1 VFO with push**. The front schematic netlist (`hardware/front_panel_schem/Netlist_front_panel_schem_2026-12-07.enet`) and the firmware both show something else.

| Item | Brief | Schematic and code |
|---|---|---|
| Buttons with LED (TSL06121, red/green lamp) | 7 | 7: SW1, SW3, SW8, SW2, SW5, SW7, SW9 on nets BTN1…BTN7. Each lamp goes through a resistor to LEDnX/LEDnY of the same n. |
| Dual concentric encoders with push (PEC11D-4120F-S0015) | **3** | **4**: SW6 = ENC1, SW11 = ENC3, SW10 = ENC4, SW12 = ENC5 |
| VFO encoder with push | 1 (large) | 1: SW4 = ENC2, an **EC11E15244G1**, a standard single EC11. Knob size cannot be read from the schematic. |
| Rings / pushes | 7 / 4 | **9 / 5**. All of them are initialised (`front-panel-controller/src/hardware/mod.rs:145-184`, `:198-202`) and mapped (`main-controller/src/front_panel/config.rs:25-31`, `:69-77`). |

Other findings:

1. **The encoder-push comments in the code are wrong.** `hardware/mod.rs:198-202` labels ids 7–11 as "encoder 1…5". The nets say: id 7 = PD5 = **ENC3SW**, id 8 = PD0 = **ENC4SW**, id 9 = PA12 = **ENC1SW**, id 10 = PC8 = **ENC5SW**, id 11 = PC9 = **ENC2SW** (VFO). Other stale comments: `config.rs:24` ("ICOM interface buttons (7-9)"; these ids are encoder pushes) and the button numbers in `main-controller/src/front_panel/types.rs:12-37`.
2. **Inner and outer ring.** The brief says ENC1 inner = id 7 (`.2` pins) and ENC1 outer = id 3 (`.1` pins). This doc assumes the same for every PEC11D: `.1` = outer, `.2` = inner. I did not check this against the PEC11D pin drawing. One turn of each knob on the bench will confirm it.
3. **Map entries with no physical source.** Encoder ids 9–29 (`config.rs:78-98`) and button ids 15–25 (`config.rs:33`, `:38-47`) have no hardware behind them. The front only sends encoder ids 0–8 (`front-panel-controller/src/tasks/encoders.rs:54`, `:92`) and button ids 0–13 plus 14 (`front-panel-controller/src/tasks/buttons.rs:55`, `:68`).
4. **The mic-connector SQL button does nothing audible.** Ids 12–14 belong to the hand-mic connector, not the panel. Id 13 toggles `SQUELCH_ENABLED` (`main-controller/src/app/tasks/buttons_task.rs:152-154`), and no module reads that value.

**This doc designs for the hardware that is actually there: 4 duals + VFO** (owner decision 1). Section 3.5 says how the scheme would shrink to 3 duals.

## 1. Mapping before the remap

### 1.1 Encoder rings

The front assigns ids in `encoders.rs`: QEI id = index (`:54`), software-decoded id = 3 + index (`:92`). Main maps ids to functions in `config.rs:69-77`. Ring functions run in `main-controller/src/app/tasks/encoder_task.rs`. The exception is Menu, which goes to the cursor (`main-controller/src/front_panel/tasks/spi_receiver.rs:213-215`).

| id | Knob (schematic) | Ring | MCU pins | Decoder | Init | Function today | Behaviour |
|---:|---|---|---|---|---|---|---|
| 0 | VFO: SW4 / ENC2 | single | PA8 / PA9 | TIM1 QEI | `hardware/mod.rs:145` | Vfo | `encoder_task.rs:47-51`. Stops scan. **TEMP 500 kHz per detent** at `:49`. |
| 1 | SW12 / ENC5 | outer (.1) | PD13 / PD12 | TIM4 QEI | `:150` | RfPower, or Mic gain when PWR/MIC mode is on | `encoder_task.rs:58-64` |
| 2 | SW12 / ENC5 | inner (.2) | PC6 / PC7 | TIM3 QEI | `:155` | Volume (velocity-scaled) | `encoder_task.rs:52-54`, `arbiters/volume.rs:68-94` |
| 3 | SW6 / ENC1 | outer (.1) | PA15 / PC10 | soft | `:164` | Band ± (stops scan) | `encoder_task.rs:39-46` |
| 4 | SW11 / ENC3 | inner (.2) | PD3 / PD4 | soft | `:168` | Microphone gain | `encoder_task.rs:55-57` |
| 5 | SW10 / ENC4 | outer (.1) | PD1 / PD2 | soft | `:172` | IF gain | `encoder_task.rs:65-67` |
| 6 | SW10 / ENC4 | inner (.2) | PC11 / PC12 | soft | `:176` | Clarifier offset (RIT/XIT) | `encoder_task.rs:68-70` |
| 7 | SW6 / ENC1 | inner (.2) | PA11 / PA10 | soft | `:180` | Menu: drives the cursor | `spi_receiver.rs:213-215`, `front_panel/tasks/cursor.rs` |
| 8 | SW11 / ENC3 | outer (.1) | PE5 / PE6 | soft | `:184` | Squelch level | `encoder_task.rs:71-73` |

### 1.2 Pushes and buttons

Button events go from `buttons.rs:47-58` (front), to the main map at `config.rs:16-35`, to `buttons_task.rs`. LEDs are driven by `main-controller/src/front_panel/tasks/button_leds/*`. LED id = button id (`button_leds/mod.rs:12-20`).

| id | Control | Net / pin | Init | Function today | Behaviour | LED |
|---:|---|---|---|---|---|---|
| 0 | BTN1 (SW1) | PE4 | `hardware/mod.rs:191` | Power | release → PowerToggle (`buttons_task.rs:44-46`) | red standby, green on (`mode_led.rs:10`, `:17-20`) |
| 1 | BTN2 (SW3) | PE3 | `:192` | Transmit (front PTT/MOX) | press/release PTT (`:47-53`) | TX (`transmit_led.rs:10`) |
| 2 | BTN3 (SW8) | PE2 | `:193` | Tone (TUNE carrier) | press/release (`:54-62`) | `tone_led.rs:17` |
| 3 | BTN4 (SW2) | PE9 | `:194` | TransmitMode cycle | press (`:63-65`) | USB/LSB green, CW red, AM off (`transmit_mode_led.rs:26-29`) |
| 4 | BTN5 (SW5) | PB14 | `:195` | RIT: Off → RIT → XIT | press (`:69-71`), `app/types.rs:101-108` | RIT red, XIT green (`rit_mode_led.rs:25-29`) |
| 5 | BTN6 (SW7) | PD14 | `:196` | RF gain: ATT / IPO / AMP | press (`:72-74`) | ATT red, AMP green (`rf_gain_mode_led.rs:26-28`) |
| 6 | BTN7 (SW9) | PD9 | `:197` | AGC (IF gain mode) | press (`:75-77`) | Manual off, Fast green, Slow red (`agc_mode_led.rs:10`, `:17-19`) |
| 7 | ENC3 push (ENC3SW) | PD5 | `:198` | Scan toggle | `:113-115` | none |
| 8 | ENC4 push (ENC4SW) | PD0 | `:199` | NR toggle | `:86-88` | none |
| 9 | ENC1 push (ENC1SW) | PA12 | `:200` | OK → cursor | `:168-173` | none |
| 10 | ENC5 push (ENC5SW) | PC8 | `:201` | MicGainSelect: ring 1 switches between PWR and MIC | `:78-85`, `front_panel/events.rs:10-25` | none (METER swaps the PWR bar for MIC: `ui/meter_screen.rs:186-187`) |
| 11 | VFO push (ENC2SW) | PC9 | `:202` | Cancel → cursor | `:174-176` | none |
| 12 | Mic PTT | PB4 | `:203` | IcomPtt | `:145-151` | none |
| 13 | Mic SQL | PB8 | `:204` | IcomSql: toggles `SQUELCH_ENABLED`, which nothing reads | `:152-154` | none |
| 14 | Mic UP/DOWN (ADC) | PA7 | `:207`, `hardware/icom_up_down.rs:6` | Band ± | `:155-161` | none |

### 1.3 Cursor and menu today (`cursor.rs`)

- **Browse.** Ring id 7 moves through the 9 fields: Band, TransmitMode, AGC, RF gain, Preselector, Filter, RF power, Volume, Squelch (`cursor_fields.rs:4-33`; `cursor.rs:89-94`). A short OK enters edit (`:80-85`). An OK held ≥ `LONG_PRESS_MS` = 1000 ms (`:29`) opens the menu on MAIN (`:75-80`).
- **Edit.** The ring edits the field (`:112-117`). OK commits (`:100-104`). Cancel (the VFO push) reverts (`:105-110`).
- **Menu.** The ring scrolls (`:139-141`). OK goes in a level (`:123-126`). Cancel goes up a level, or closes at the top (`:128-137`). The menu holds only info pages: Radio Info, Power Info, Hardware, Error Log (`front-panel-controller/src/state/menu_model.rs:31-76`).

### 1.4 Problems with the current mapping

- The 5 pushes follow 5 different rules: feature toggle (Scan, NR), cursor OK with a long press, cursor Cancel, ring-role switch (PWR/MIC), and a VFO push that cancels.
- Mic gain sits in two places: ring id 4, and ring id 1 in MIC mode.
- Band, RF power, Volume and Squelch each have a ring **and** a cursor field.
- DSP width and shift work in the DSP (`app/dsp_module.rs:65-70`, `:290-302`), but only while the DSP filter is on. The DSP filter defaults to off (`arbiters/dsp_filter.rs:17`), and none of the three has a physical control.
- No TX guard was found on the Band ring or on cursor edits. `frequency.rs:73-80` switches bands whatever the radio is doing.

## 2. Candidate schemes

Each scheme below is complete for the 9 rings, 5 pushes and 6 free buttons.

### A: fixed knobs, one MULTI ring, one push rule

- Every ring has one function that never changes with RX, TX, cursor or menu. The only exception is the MULTI ring (SW10 inner after the owner's swap, section 3.2), which drives the cursor and menu on MAIN.
- Each value knob's outer ring has one **alternate** function, reached by a long push and shown on screen. Rarer settings live in MULTI fields and the menu.
- Buttons keep fixed functions. Their printed labels and LEDs stay true.
- Rigs that work this way: Kenwood/Icom-style dedicated concentrics (IC-7300 AF/RF-SQL and TWIN PBT), plus Elecraft KX3-style dual-function knobs, where tap or hold switches a knob between two functions and the screen shows which one is active.

### B: Icom-style MULTI with a context quick list

- The VFO, AF/SQL and RIT rings stay fixed. Pushing MULTI opens a short list that depends on context: in RX, IF gain, BW, SHIFT, NR level, NB level; in TX, PWR, MIC, COMP; in CW, WPM and pitch. You pick an item with MULTI and adjust it with MULTI.
- Rigs that work this way: IC-7300 and IC-705, where pushing MULTI opens a list for the current context.
- On this panel, B leaves ENC3 and ENC4 (4 rings) with little to do. It turns PWR, MIC, BW and SHIFT, all used without looking today, into a sequence of look, push, turn and push.

### C: Yaesu FUNC page with soft keys

- MULTI selects a page (RX, TX, DSP, CW). Five buttons become soft keys F1–F5, and their labels are drawn on the display edge next to them. TX stays fixed, because PTT can never be a soft key.
- Rigs that work this way: the Yaesu FT-710 FUNC knob (pick a function on screen, then turn it) and the Kenwood TS-890 F-keys (key labels on the screen above the keys).
- C only works if the buttons sit right next to a display edge. The panel has no soft keys under the displays, and the repo has no panel drawing to check either way. Button LEDs would also have to change meaning per page.

### Comparison

| Criterion | A: fixed + MULTI | B: MULTI quick list | C: FUNC + soft keys |
|---|---|---|---|
| Use without looking | **Best.** 8 of 9 rings never change role, and the alternate reverts on its own | Medium. AF/SQL/RIT/VFO only; the rest need the screen | Poor. Button meaning changes per page |
| Discoverability | Good, with knob legends on screen | Good: the list says what you can adjust | Best: everything is labelled |
| Same in RX, TX and menus | High. One push rule; only MULTI changes role | Medium. List contents change with mode and TX | Low. Page and button roles change |
| Uses the hardware | All 9 rings and 5 pushes | Leaves ENC3 and ENC4 idle or duplicated | Buttons used; rings under-used |
| Change from today | Small. Most rings stay; 4 move (section 4.5) | Medium. New quick-list UI | Large. New page model and soft keys |
| Firmware cost | Low to medium. Remap in `config.rs`, a push classifier, knob layers, legends | Medium. Quick-list model, protocol change, UI | High. Pages, soft-key labels needed before anything works, LED-by-page |
| Fit with r793o3 (cursor on MAIN only) | Direct: MULTI = that cursor | Needs a second MULTI view | Conflicts: the FUNC page competes with the cursor strip |

**Recommendation: A.** This panel has 9 rings, which is more than an IC-705 or an FT-710. Dedicated rings are the cheapest way to get use without looking. B's quick list is worth having only inside MULTI, for rare items, and A already puts those in MULTI fields. C needs physical key-to-screen alignment that the hardware does not appear to have.

## 3. Recommended scheme (A)

### 3.1 Rules

1. **Fixed roles.** The VFO ring and all outer and inner rings of SW11, SW6 and SW12 do the same thing in every context. Exceptions: a ring is ignored when locked or when a TX guard applies (3.3), and a value knob's outer ring can be switched to its alternate (rule 3).
2. **Short push = the knob's switch.** It turns on or off (or steps) the feature the knob adjusts, and the screen shows the state next to the knob's legend.
3. **Long push = the knob's alternate.**
   - Value knobs (SW11, SW6, SW12): the outer ring switches to its alternate function. Its legend is drawn inverted. It reverts after `ALT_IDLE_MS` (proposed 10 s) without a turn, or on another long push.
   - Navigation knobs: VFO long = dial LOCK. MULTI long = back.
   - Every knob uses one `LONG_PRESS_MS`, today's 1000 ms (`cursor.rs:29`). The owner can change it.
4. **One context ring.** Only MULTI (SW10 inner) changes role: browse, edit or menu. Its context is always shown on MAIN.
5. **Buttons are fixed.** Each button has one function. Its silkscreen label and LED colour are the whole interface; nothing about buttons is drawn on screen.

### 3.2 Knob and button assignment

The owner adopted a role swap after seeing the panel: Band/MULTI is on **SW10** (under MAIN), and PWR/RIT is on **SW6** (under METER). In the first draft these were the other way round. From here on, knobs are named by their silkscreen SW number; the ENCn net names and ids stay as in section 1.

| Knob | Outer ring | Inner ring | Short push | Long push |
|---|---|---|---|---|
| VFO: SW4/ENC2 (id 0, push 11) | n/a (single ring): tune (10 Hz fine, 1 kHz coarse) | — | step fine ⇄ coarse | dial LOCK on/off |
| SW10 / ENC4 nets (outer 5, inner 6, push 8), under MAIN | Band ± | **MULTI** (cursor / menu) | enter: browse→edit, edit→commit, menu→enter item / change setting | back: edit→revert, browse→cursor home, home→open menu, menu→up/close |
| SW12 / ENC5 nets (outer 1, inner 2, push 10), far right | SQL level; **alt: IF gain** | AF volume | AF mute on/off | outer SQL ⇄ IF gain |
| SW6 / ENC1 nets (outer 3, inner 7, push 9), under METER | RF PWR; **alt: MIC gain** | RIT/XIT offset | clarifier Off → RIT → XIT | outer PWR ⇄ MIC |
| SW11 / ENC3 nets (outer 8, inner 4, push 7), under the SPECTRUM–MAIN gap | DSP SHIFT; **alt: NR level** | BW: crystal filter presets CW-Narrow 1.0k ⇄ Narrow 2.4k ⇄ Medium 3.0k ⇄ Wide 6.0k (clockwise widens, stops at the ends) | DSP filter on/off | outer SHIFT ⇄ NR level |

| Button | Function | LED |
|---|---|---|
| BTN1 | POWER (reserved) | as today |
| BTN2 | TX / MOX | as today |
| BTN3 | TUNE (carrier) | as today |
| BTN4 | MODE cycle | as today (USB/LSB green, CW red, AM off) |
| BTN5 | **NR on/off.** Today this is RIT; RIT moves to the SW6 push | green = NR on |
| BTN6 | ATT / IPO / AMP | as today |
| BTN7 | AGC | as today |

Notes on the choices:

- **AF and SQL share a knob** (IC-7300 AF/RF-SQL style). IF gain is SQL's alternate because it only matters with AGC off. While AGC is Manual, the SW12 legend shows the IF value next to SQL.
- **PWR, MIC and RIT share a knob.** PWR ⇄ MIC is today's pairing (`events.rs:10-25`), moved from a short push to a long push. RIT on/off moves onto the knob that sets the offset, which frees BTN5 for NR.
- **BW and SHIFT share a knob** (twin-PBT style). The short push is DSP filter on/off, because BW and SHIFT only take effect while it is on (`dsp_module.rs:290-302`). **BW lives only on SW11 inner**; it is not a MULTI field. The ring steps the filter width shown as `BW 2.7k`. Whether it steps the filter presets (Wide / Medium / Narrow / CW-Narrow) or the DSP width is a step 5 detail; either way there is one BW control.
- **NB** has no physical control, so it becomes a MULTI field (the sixth key on MAIN, the NB level OFF/1–10) as well as a header flag (NB activity). **Scan** (formerly the SW11 push) is rare and belongs in the menu; it has no menu item yet (the front menu cannot send main commands; open item).
- **Alternates** revert to the primary after `ALT_IDLE_MS` = 10 s without a turn of that ring, or on another long push. `LONG_PRESS_MS` = 1000 ms for every push; the long action fires while the push is still held.
- **Why the swap:** MULTI drives the cursor strip on MAIN, so its knob sits under MAIN. PWR/MIC and RIT/XIT are adjusted while watching PO/SWR/ALC, so that knob sits under METER, where its legend lives.

### 3.3 Control × context

Contexts:
- **RX**: the radio is receiving and MULTI is in browse.
- **TX**: the radio is transmitting (PTT, MOX or TUNE).
- **Edit**: MULTI is editing a field.
- **Menu**: the menu is open on MAIN.

Class:
- **P**: physical only.
- **P+UI**: physical, and shown or editable on screen.
- **UI**: only through MULTI or the menu.

Proposed TX guards are marked **[G]**. They are owner decisions; today none exist.

| Control | RX | TX | Edit | Menu | Class |
|---|---|---|---|---|---|
| VFO ring | tune (ignored if LOCK) | ignored **[G]** (today it tunes) | tune | tune | P+UI (freq, step, LOCK on MAIN) |
| VFO short push | step fine ⇄ coarse | same | same | same | P+UI |
| VFO long push | LOCK on/off | same | same | same | P+UI |
| SW10 outer | Band ± | ignored **[G]** | Band ± | Band ± | P+UI (band on MAIN) |
| SW10 inner (MULTI) | browse fields | browse | edit the selected field | scroll the menu | P+UI |
| SW10 short push | enter edit | enter edit (TX-safe fields only **[G]**) | commit | enter item | P+UI |
| SW10 long push | cursor home; at home, open menu | same (no TX guard yet) | revert and leave edit | up a level, or close at the top | P+UI |
| SW12 inner | AF volume | AF volume | AF volume | AF volume | P+UI |
| SW12 outer | SQL (alt: IF gain) | same | same | same | P+UI |
| SW12 short push | mute on/off | same | same | same | P+UI |
| SW12 long push | SQL ⇄ IF | same | same | same | P+UI |
| SW6 inner | RIT/XIT offset | offset (XIT applies) | offset | offset | P+UI |
| SW6 outer | RF PWR (alt: MIC) | same, live | same | same | P+UI |
| SW6 short push | clarifier Off→RIT→XIT | same | same | same | P+UI |
| SW6 long push | PWR ⇄ MIC | same | same | same | P+UI |
| SW11 inner | BW | BW | BW | BW | P+UI |
| SW11 outer | SHIFT (alt: NR level) | same | same | same | P+UI |
| SW11 short push | DSP filter on/off | same | same | same | P+UI |
| SW11 long push | SHIFT ⇄ NR level | same | same | same | P+UI |
| BTN1 POWER | power toggle | power toggle | power toggle | power toggle | P (LED) |
| BTN2 TX | MOX | MOX release | MOX (ends edit as commit) | MOX (closes menu) | P+UI (TX badge) |
| BTN3 TUNE | carrier | carrier | same as TX | same as TX | P+UI |
| BTN4 MODE | cycle | ignored **[G]** | cycle | cycle | P+UI |
| BTN5 NR | on/off | on/off | on/off | on/off | P+UI |
| BTN6 ATT/IPO/AMP | cycle | ignored **[G]** | cycle | cycle | P+UI |
| BTN7 AGC | cycle | ignored **[G]** | cycle | cycle | P+UI |
| Mic PTT / UP-DOWN | PTT / Band ± | PTT / ignored **[G]** | same | same | P (connector, outside the panel) |
| Mic SQL | **to decide:** re-point it to mute, or drop it (today it has no effect) | | | | P |

UI-only functions, reached through MULTI fields or the menu. All already have arbiters, and the starred ones have a consumer today:
- **Fields:** Band, Mode, AGC, ATT/IPO/AMP, Preselector\*, NB on/off and level\*. The filter (Wide / Medium / Narrow / CW-Narrow, `app/types.rs:52-90`) is no longer a field: it is on SW11 inner.
- **Menu:** Scan\*.
- **Menu:** COMP\*, VOX\*, ANF\*, CW peak\*, Audio AGC\*, TX/RX EQ\*, CW keyer (WPM, pitch, weight, break-in)\*, plus today's info pages.

**MULTI cursor (implemented after the bench review).** The cursor visits every on-screen control, one stop per item, in the order the displays sit on the panel, outer ring before inner:

| Index | Stop | Display | Edit with MULTI |
|---:|---|---|---|
| 0 | SFT (alt NR) | SPECTRUM, SW11 outer tab | as the SW11 outer ring (layer applies) |
| 1 | BW | SPECTRUM, SW11 inner tab | filter preset |
| 2 | Band | MAIN row 1 left | band ± |
| 3 | Mode | MAIN row 1 centre (**home**) | mode cycle |
| 4 | AGC | MAIN row 1 right | AGC toggle |
| 5 | RF | MAIN row 2 left | ATT/IPO/AMP cycle |
| 6 | PRE | MAIN row 2 centre | preselector |
| 7 | NB | MAIN row 2 right | NB level |
| 8 | PWR (alt MIC) | METER, SW6 outer tab | as the SW6 outer ring |
| 9 | RIT/XIT | METER, SW6 inner tab | clarifier offset |
| 10 | SQL (alt IF) | METER, SW12 outer tab | as the SW12 outer ring |
| 11 | VOL | METER, SW12 inner tab | AF volume (unmutes) |

The cursor stops at both ends (no wrap across the panel). A long push in browse returns it to **home, the Mode key in the centre of MAIN**; a long push at home opens the menu. A long push in edit reverts. Fields with a ring are edited through the same function the ring drives, so the active alternate applies, and they revert by turning back.

### 3.4 Showing context-dependent roles on screen

**Visible band.** The enclosure hides the top and bottom rows of each display. One constant, **`LABEL_SAFE_ROWS = 6`** (the owner will confirm), marks them. Every control-role label (knob legends, MULTI chips, the LOCK, MUTE and step marks, menu hints) must lie wholly inside rows 6 to 128 of the 135. Edge rows may hold decoration only: frame lines, the waterfall, background fills.

**Minimum text size.** One constant, **`MIN_LABEL_FONT = FONT_9X18`** (embedded-graphics mono), applies to every caption, chip and role label. Today's captions use FONT_6X10, which is too small at arm's length. At 9×18 a line holds 26 characters, and the visible band holds 6 such lines. When something does not fit, the layout changes instead of the text shrinking:
- fewer items per row
- shorter captions (`SQL`, `IF`, `PWR`, `MIC`, `BW`, `SFT`, `NR`)
- a second MULTI page

The product renderers use the same two constants (`front-panel-controller/src/ui/theme.rs`).

**Panel geometry** (from the owner's panel photo). The displays sit left to right: SPECTRUM, MAIN, METER. The encoders are in a row below them, and the 7 buttons sit at the outer left and right edges.

| Knob | Nearest display | Edge | Horizontal slot | Legend |
|---|---|---|---|---|
| SW11 (SFT / BW) | SPECTRUM (and MAIN) | bottom | under the SPECTRUM–MAIN gap | SPECTRUM bottom-right: `SFT` and `BW` tabs |
| SW10 (Band / MULTI) | MAIN | bottom | centre-right | the MULTI strip on MAIN (band is a key) |
| SW6 (PWR / RIT) | METER | bottom | left half | METER bottom-left: `PWR` (or `MIC`) and `RIT`/`XIT` tabs |
| VFO SW4 | METER | right side | in the ring right of METER | MAIN: step underline and LOCK |
| SW12 (SQL / AF) | METER (farthest) | right | far right, below the right buttons | METER bottom-right: `SQL` and `VOL` tabs |

**How a knob legend is read.** Each value knob has a pair of tabs on the display nearest it, always outer ring on top and inner ring below: SW11 at the bottom right of SPECTRUM (SFT over BW), SW6 at the bottom left of METER (PWR over RIT), SW12 at the bottom right of METER (SQL over VOL). SW10 has no tabs: its outer ring is Band (the Band key), its inner ring is MULTI. Every tab starts with a ring pictogram:

| Pictogram | Meaning |
|---|---|
| large ring drawn solid, small dot hollow | this tab is the **outer** ring |
| large ring faint, small dot filled | this tab is the **inner** ring |
| large ring filled solid with the dot knocked out (swapped fill) | the outer ring is on its **alternate**; the caption names it (`MIC`, `IF`, `NR`) and the tab is violet |

The cursor is a cyan ring drawn **outside** the tab, so it shows on every fill: idle, alternate (violet), edit (amber) and in TX. Edit fills the tab amber. A value drawn dim means the function is off (SFT while the DSP filter is off, RIT while the clarifier is off, VOL while muted shows `MUTE`). Goldens: `docs/screen-spectrum.png`, `docs/screen-meter*.png`; `tests/screenshots.rs` checks the safe band, overlap and contrast of every tab state.

**What appears, where and when:**

| Label | Where | When | Content |
|---|---|---|---|
| Knob legend for SW11, SW6, SW12 | Tabs (one per ring, outer above inner) with the ring pictogram, on the display nearest the knob, inside the safe band | Always, in RX and TX | e.g. `SQL 3` / `VOL 40`, `PWR 50` / `RIT +0.12`, `SFT +150` / `BW 2.4k`. The alternate: `IF 60`, `MIC 30`, `NR 40` with the swapped pictogram. Push-switch state: `VOL MUTE`; `RIT`/`XIT`/`RIT OFF`; SFT dimmed while the DSP filter is off |
| Turn feedback | The same legend item | 1.5 s after the ring is turned | That item is highlighted (r793o3 browse colour). No pop-ups |
| VFO step | MAIN, an underline under the frequency digit one detent changes | Always | The underline sits under the digits, which are inside the safe band |
| VFO LOCK | MAIN header line, right end (inside the safe band) | While locked | `LOCK` badge (amber) |
| MULTI browse / edit | MAIN cursor strip (r793o3) | RX and TX | Chips with live values; one chip highlighted for browse, filled for edit |
| MULTI back hint | the menu title line | In the menu | `HOLD=BACK` |
| Menu | MAIN | While open | S1 rows in `MIN_LABEL_FONT`: `label .... value`, groups end in `>`. Tree: Display (Theme Dark/Light), Power (PD profile, VBUS, PA, 3V3 rail), Errors, About (Firmware) |
| Band | MAIN status | Always | As today |
| Buttons | None on screen | — | Silkscreen and LED. NR also gets a header flag on MAIN, because BTN5's LED colour changed meaning (green = NR on) |
| RIT/XIT | METER SW6 inner tab | Always | The MAIN status row no longer repeats it; that room holds NR and LOCK |

In TX, METER shows the TX meters (PO, SWR, ALC). The SW6 legend is the one that matters, so it stays visible below the bars, never in a bar row.

### 3.5 With only 3 duals

If one dual turns out not to be fitted, the DSP knob is the one that goes. DSP on/off, BW, SHIFT and NR level become MULTI fields. The other two value knobs keep their pairings on whichever two duals remain. The push rule does not change.

## 4. Steps toward the scheme, smallest first

Every step leaves every function reachable. "Main" means `main-controller` only, with no change to the front link. Steps 1–8 change no front event ids. The front already sends press and release for every id (`buttons.rs:47-58`) and a delta for every ring (`encoders.rs:52-62`, `:90-100`).

Status after this change: steps 1–7 and 10 are **done**, 9 is done for the knob legends, LOCK, step mark, MUTE and NR flag, 8 and 11 are **open** (owner decisions).

| # | Change from the old mapping | Firmware work | Where | Depends on |
|---:|---|---|---|---|
| 1 | VFO tunes in real steps | Replace the TEMP 500 kHz step with a coarse/fine step table | `encoder_task.rs:49`; `arbiters/frequency.rs` | — |
| 2 | MULTI long push = back in edit and menu (VFO Cancel still works) | `OkRelease` with held ≥ `LONG_PRESS_MS` acts as Cancel in Editing and Menu | `cursor.rs:97-143` | — |
| 3 | One short/long rule for all encoder pushes | A push classifier in `buttons_task` for ids 7–11: short fires on release under the threshold, long fires once the threshold is reached. `cursor.rs` uses short/long instead of its own timing (`:56-85`). Remove the unused `_last_event_time` (`buttons_task.rs:39`) | `buttons_task.rs`, `front_panel/events.rs` (`CursorCommand`), `cursor.rs` | 2 |
| 4 | VFO push = step (short) and LOCK (long); Cancel leaves the VFO push | `config.rs:31`: id 11 → new VFO push function. New `FrequencyCommand` step and lock (or a lock flag in `encoder_task`) | `config.rs`, `types.rs`, `encoder_task.rs`, `arbiters/frequency.rs` | 3 |
| 5 | Knob pairs and alternates (section 3.2) | Replace `PowerEncoderMode` (`events.rs:10-25`) with per-knob layer state (primary or alt, `ALT_IDLE_MS` revert). `encoder_task` resolves ring + layer to a function. Ring remap `config.rs:70-77` (swapped SW10/SW6): id 1 → Squelch / IfGain, id 3 → RfPower / Microphone, id 5 → Band, id 6 → Menu (MULTI), id 7 → Clarifier, id 8 → DspShift / NrLevel, id 4 → BW. `spi_receiver.rs:213-215` routes MULTI by function (`EncoderFunction::Menu`), not by id, so the move needs no front change. Push remap `config.rs:25-30`: id 7 → DSP filter toggle (`DSP_FILTER_CMD`), id 8 → cursor OK/back (MULTI), id 9 → clarifier cycle (`CLARIFIER_MODE_CMD`), id 10 → mute; long pushes swap layers. Every target arbiter already exists | `config.rs`, `types.rs`, `encoder_task.rs`, `buttons_task.rs`, `events.rs` | 3 |
| 6 | BTN5 = NR (RIT is now the SW6 push) | `config.rs:20` id 4 → NoiseReduction. The LED follows `NR_ENABLED` (new LED task, or re-point `rit_mode_led.rs`) | `config.rs`, `button_leds/` | 5 |
| 7 | AF mute | Mute toggle in the volume arbiter: save the level, set 0, restore | `arbiters/volume.rs` | 5 |
| 8 | TX guards **[G]** | Ignore the Band ring, VFO, MODE, ATT, AGC, menu open and non-TX-safe edits while in TX. Owner picks the layer: the input tasks reading `MODE`, or the arbiters | `encoder_task.rs`, `buttons_task.rs`, `cursor.rs` or arbiters | owner decision |
| 9 | On-screen legends, LOCK, step mark, MUTE, NR flag | New `RadioState` fields: knob layers, lock, step, mute, DSP on, BW, SHIFT, NR level, IF gain. Front renderers draw legends inside `LABEL_SAFE_ROWS` in `MIN_LABEL_FONT`. Both MCUs; waits for the style pick | `common` protocol types, `front_panel/tasks/radio_state.rs`, `front-panel-controller/src/ui/*` | 5 (style S1 and panel geometry decided) |
| 10 | Cursor field set revision | Fields that now have rings leave the strip (RF power, Volume, Squelch, Filter/BW); NB joins it; Scan goes to the menu. Final strip: Band, Mode, AGC, RF, PRE, NB. Revisit `snapshot_value` and `revert_value` | `cursor_fields.rs`, `cursor.rs:152-255`, `ui/main_screen.rs` | r793o3 |
| 11 | Clean up stale comments and dead map entries (section 0) | Edit comments only if the owner allows it (project rule on comments). Remove ids with no physical source | `hardware/mod.rs:198-202`, `config.rs:24`, `:33`, `:38-47`, `:78-98`, `types.rs:12-37` | owner |

Steps 1 and 2 are independent and take minutes. Step 5 is the main one: it is mostly remapping and one layer type, because every arbiter it targets already exists. Step 9 is the only one that changes the main↔front protocol.

## 5. Owner decisions

1. ~~3 or 4 dual encoders~~ Decided: 4 dual PEC11D + VFO, 6 free buttons.
2. Confirm that `.1` = outer and `.2` = inner on every PEC11D.
3. ~~Panel geometry~~ Decided from the panel photo (3.4), with the SW10/SW6 role swap and BW only on SW11. Still to confirm: `LABEL_SAFE_ROWS = 6` and `MIN_LABEL_FONT = FONT_9X18`.
4. TX guards **[G]**: which to adopt, and in which layer.
5. Mic-connector SQL button: mute or drop.
6. `ALT_IDLE_MS` (10 s proposed) and `LONG_PRESS_MS` (1000 ms today).
7. VFO coarse and fine step values.
