# Changelog

All notable changes to agentee are listed here. The format follows
[Keep a Changelog](https://keepachangelog.com/en/1.1.0/) and versions follow
[Semantic Versioning](https://semver.org/).

## [Unreleased]

### Added
- `route --reroute --allow-worse` (MCP `allow_worse`) writes the board also when a net has more open connections than before.
- `edit pcb untrack` takes `--layer`.

### Changed
- The MCP tools refuse a setting they do not have, or of the wrong kind, and say what they take.
- `route` goes on up to four more times when at most eight connections are left over, and keeps the
  best result. Such a run takes longer.
- `route --reroute` writes nothing when a net would have more open connections than before, and lists the nets under `worse`.
- `route --dry-run --reroute` routes without the old copper, as the run that writes does.
- `route` reports the nets a glob left to their pour as `left_to_planes`.
- `edit pcb untrack X,Y X,Y` refuses a span that has tracks on more than one layer instead of cutting all of them.
- `fab` refuses a layout when its board, its schematic, or a symbol or footprint it uses has errors, not only the layout itself.
- `route connection` in `agentee view` uses the same router as `agentee route`. It is faster.
- `route` and `layout` put one microvia on another where `stacked_microvias` is on, the one underneath is filled and staggered ones do not fit.
- `route connection` in `agentee view` no longer puts a microvia on a buried via, or on one that is not filled.
- `route` and `layout` fail when none of the vias of a net's class, or none named with `--via`, can be drilled in the lamination, instead of taking another via of the board.
- `check` reports two boards, schematics or layouts of the same name as an error, since only the first is ever used.
- `check` holds a layout that places a sheet of another design by itself to the electrical checks of
  a whole design, and `fab` refuses it when they find an error.
- `agentee view` runs one job at a time and takes no edits while the placer or the layout engine works out a new layout.
- `testplan --measured` says whether the board `passed`, `FAILED` or is `incomplete`. It refuses two
  values for one test point and a plan older than the schematic. It exits 0 only when the board
  passed, so also 1 when it is incomplete.
- `testplan` gives the limit of a current sense point in the volts across the shunt, not in amps.
  In `--csv`, `min` and `max` of a logic level are what the pins stand, not the forbidden band. A
  stored plan from before counts as stale.

### Fixed
- A wrong net name in `fence`, `nets` of `[[fanouts]]`, `[[match_groups]]`, `[[interfaces]]`, `[test]` or
  `[engine.planes.layers]` is an error. It was left out without a word. A glob that matches no net is a warning, but the
  planes take names only.
- A name or glob in `[[domains]]` that no layout of the board has a net for is an error. The net it meant was in no domain,
  with no more than a warning, and its isolation barrier was not checked. `check` can so find errors in a board it passed before.
- `route`, `tune`, `neck`, `tie` and `testpoints` refuse a net in `--nets` that the board does not have, and a list that
  matches none.
- A track being drawn in `agentee view` could end up on another net when nets were added to the schematic or taken out
  meanwhile. It is dropped now, and so is a route that is still running, with a note.
- `tie` puts down no via that ends before the plane, and no longer takes such a via near the pad as a tie.
  It counted both as tied.
- A `[[fanouts]]` entry whose vias do not reach a pad is an error. It put the first one in the pad all the
  same, where it joined nothing.
- A part drawn as several units is not fitted when any of them has `dnp` or `assembly = "no"`. `bom` left
  it out, while `fab`, the checks and the sims went by the first unit or by each for itself.
- `import board` stops when the `.kicad_pro` beside the board cannot be read, and says so when there is
  none. It imported the board without its net classes and design rules.
- `import board` keeps vias apart that differ only in the size of their backdrill.
- `edit` writes nothing when a file would no longer open, as with `via GND 5,5 --count -1`.
  It left the broken file, which it then refused to edit. `agentee view` saves no such file either.
- A layout no longer opens with a stitching `pitch`, a routing `grid` or `tile` or a plane `step` that
  is not above zero, or with a `[place]` keepout or a stitching outline of fewer than three points.
  `check` or `layout` never ended with some of them, and left the others out without a word.
  `route --grid` refuses such a grid too, and `agentee view` no longer turns one down to zero.
- `testplan --measured` no longer passes a logic level above the `max` or below the `min` of a pin on
  the net.
- `edit sch add REF SYMBOL` works without a value, and new parts no longer land on top of large
  symbols. A batch error names its line.
- `edit pcb` takes the only board and schematic as `check` does, and `board` and `schematic` can
  be set when there are several.
- Unrouted pads, dropped routes, unplaced parts, overlapping symbols and thin silk now say what
  to change.
- `layout` lists the connections it left open, naming the pads.
- `route` and `layout` find the way out of a pad that is a little narrower than its track; they
  could only leave it with a via.
- `route` says how many connections the new copper really makes. On a grid of 0.1 mm or coarser it
  counted two small pads that lie close together as joined with nothing drawn between them.
- `layout --from finish` says which tracks and vias it keeps as they are because their net is gone.
- `route` and `layout` no longer leave a gap where two tracks of a net run into each other and both
  were cut back, which they counted as joined.
- `route` and `layout` use the width a class gives its tracks on each layer (`widths`) also when
  they check the new tracks against the rules and cut them back. They took its `track_width`.
- The drill files, the 3D board and `agentee view` turn a slot in a pad at an angle the right way on
  parts on the back of the board. They mirrored the pad but not the slot.
- Pours, length tuning, test points and the notes on holes in pads go by the shape of a slot, not a
  round hole as wide as the slot is long.
- `route` and `layout` keep vias clear of the ends of slots in pads. They kept clear of a round hole
  as wide as the slot, and the via was dropped after.
- Backspace while drawing a track in `agentee view` goes back to the layer the last via came from,
  also on the toolbar. Tracks of a class with `widths` show at the width of their layer at once.
- `route --nets '*' --reroute` no longer deletes the tracks and vias of plane nets, which it does not route again.
- `route --reroute` no longer deletes the old tracks and vias when it stops with an error, as with a mistyped via name.
- `check` reports schematics that include each other in a loop; the parts of one were left out in silence.
- `check` reports a net named twice in a schematic that has sheets; the two were joined in silence.
- `pinswap` writes only the schematics of its own design, not others in the project with a part of the same name.
- `testpoints` finds a net on a sheet that two designs share, and puts the new part on the first
  sheet, in the order they are named, that has the net.
- A pin swap that `agentee view` cannot write to the schematic shows as a failure.
- Saving in `agentee view` no longer overwrites a layout file that changed on disk; it asks which version to keep.
- A layout engine or placer result no longer hides a change made to the file while it ran.
- A crash in the router, placer or layout engine no longer leaves the editor paused, and one in the new layout or part dialogs no longer leaves them busy for good.
- `agentee view` says so when reading the project crashes, instead of showing the old one as if it were current.
- `fix match` shows why its search failed instead of starting it again without end.
- The preview in `add part` no longer shows the part chosen before while the next one loads.
- `load the file` with a file that does not parse shows the error instead of closing the window.
- `check` names the right track in the messages about loose ends, sharp corners, overlaps and clearances when an earlier track in the file has an error.
- `route` and `layout` stagger microvias in a tight spot, as the way out of a pad with copper all around it. They kept them as far apart as the largest drill of the board needs.
- A differential pair stays coupled through a keepout that lists both of its nets, and beside an isolation barrier.
- `route` and `layout` join tracks of a net that leave a pad the same way. They dropped one of them for doubled copper, which left its connection open.
- `route` ends its tracks at the centre of large square and round pads again, not just inside their edge.
- An MCP tool called with `dry_run` as text, `"true"`, or misspelled wrote the files.
- `route` and `layout` no longer leave a small pad open because a track of another net lies across
  its only way out; that track moves.
- `edit` writes only the files it changes. It put back the old text of any file of the project that
  was saved while it ran. When the file it changes was saved meanwhile, it stops and says so.
- An entry added by hand (`edit pcb`, `agentee view`) after `layout` has routed a board no longer
  goes into the section of the engine, where the next run deleted it. Removing the entry below a
  section no longer takes its `# end plan` line along.
- A list that a file writes inline, `tracks = [{ .. }]`, is edited like one of `[[tracks]]` entries,
  and written as such. `edit` and `place` deleted what it held, `route`, `tie` and `testpoints`
  left a file that does not load, and `layout`, `silk` and `untrack` refused it.
- `layout` keeps the vias of the route that name no `via`, and all of a `count`, when it does not
  route anew. It took them out and routed those connections again without a word.
- `layout` says so when routing anew deletes the old route of a net that the schematic no longer has.
- `agentee view`: taking a via out of the middle of a row no longer makes the next edit hit another
  via.
- `route`, `layout`, `tie`, `testpoints` and `new` write a name with a `"` or a `\` in it so that the
  file can be read again.
- `pinswap` also swaps a pin that the schematic gives by its name. It stayed where it was, so two
  nets could end up on one pin. Text that only looks like a pin is left alone.
- `check` reports a `via` name in `[[vias]]`, `[[fanouts]]` or `[[stitching]]` that the board does not
  have. It took the first via of the board without a word. A `[[vias]]` entry with an empty name, as
  `layout` has written, now gets the via of its net class.
- `testplan --measured` no longer passes a reading of `nan`, or one that is over its limit by less
  than the rounding. A value that is no finite number is an error.
- `testplan --measured` no longer lets a blank row hide the reading before it, or reads `0,5` as 0.
- `layout --from finish` stops at a via of the route whose type the board does not have, and writes
  nothing. It took the via out, routed the net again another way and said nothing.
- `import board` keeps every net that has a pin or copper. It left out those with one pin or none, and
  `check` then said their tracks and vias were on a net that is not in the schematic. KiCad's
  `unconnected-...` nets stay out unless copper is drawn on them.
- `import board` says how many tracks, vias and zones without a net it leaves out.

## [0.6.0] - 2026-12-28

### Added
- Releases ship a `.deb` for x86_64 and aarch64, published to apt.v0l.io, and an `agentee-bin` package for the AUR that declares the window libraries it loads at run time.

### Fixed
- The `.deb` depends on the window and graphics libraries, so `agentee view` starts on a clean Debian or Ubuntu.
- The layout editor shows the layer you are routing on, so a track drawn on `B.Cu` after a via is no longer invisible.
- The layout toolbar wraps the free/snap toggle to the next row in a 1280x800 window instead of drawing it off screen.
- `check` reports an error on a layout when the project has no board, instead of dropping it and exiting 0.
- `route` with only some nets named goes around pads across an isolation barrier instead of dropping the track.
- `check` and `library verify` hold a plated round hole inside an SMD pad of the same number (thermal vias) to the via annular ring, not the component hole ring.
- `check` on a single file loads the other files beside it, so it no longer reports false errors. A missing path and a wrong extension say so plainly.
- `check` no longer reports clearance errors for gaps that sit exactly on the DRC epsilon (30 false errors on `examples/hackrf-pro`).

## [0.5.0] - 2026-11-16

### Added
- `testplan NAME [--md|--csv]` (CLI and MCP) writes `NAME.testplan.toml`: the expected reading, tolerance, conditions and bring-up order for every test point, derived from the schematic, with `unknown` where there is no model. `--md` prints a procedure with checkboxes, `--csv` a fixture list. `check` reports `testplan-missing` and `testplan-stale`.
- `testplan NAME --measured FILE.csv` compares readings (`ref` and `measured` columns, as `--csv` writes them) with the plan: pass or fail per pad and by how much, and exits 1 on any failure.
- `testplan` covers digital, clock, RF and power-off checks: logic levels from a logic sim, pull ups and receiver V_IH/V_IL (else `depends on firmware` with the pin names), crystal and oscillator frequency with ppm, RF level from an RF sim result with a probe warning, and an `[[unpowered]]` list (rail to ground resistance, continuity between pads on one net, protection diode drop) printed first in `--md`. `--measured` passes a logic pad that reads a valid high or low and fails one in the forbidden band.
- `agentee view` has a `test plan` tab (`--select "test plan"`): test point pads in bring-up order, with the expected reading, basis, conditions and sources in the details panel.
- Hand assembly saves the new on-shelf stock: a `save stock` key (or `S`) previews and subtracts each placed group from the part's own stock, never below zero, once per group, with a put back on undo. `assemble NAME --consume [--steps 1,2]` does the same from the CLI and MCP.
- `reflow` (CLI and MCP) works out a board's reflow profile from `NAME.reflow.toml`: every part's sourced limits (library `[reflow]` table, package defaults marked assumed) and the paste window give the stages, the limiting part and margins, hot and cold joints from a thermal model, double sided pass order and MSL floor life, oven setpoints, thermocouple advice, a CSV and an SVG plot. A conflict names the parts and offers options. `examples/lna` has a worked profile.
- `history` in the viewer opens the project as it was at any earlier commit, read from git into memory, so a board ordered at a commit can be reopened for assembly without a checkout. Saving is blocked while viewing a revision. `working copy` goes back.

- `autoroute` picks its time limit from the board's profile (#199).
- The LNA library parts take their reflow limits from the exact datasheets.

### Fixed
- Errors show as a toast in the viewer.
- The viewer tests no longer panic on egui 0.37.

## [0.4.1] - 2026-11-01

### Fixed
- Copy and paste work again and links open in the browser, which the egui 0.37 bump had broken.

## [0.4.0] - 2026-10-31

### Added
- Circuit sims check transient peak, RMS, frequency and THD, plot a spectrum, and check harmonic
  and conducted emissions. Varistor and potentiometer blocks, surge and burst drives, and a logic
  simulator.
- Op-amp models with per-rail headroom, slew rate, bias current, PSRR and 1/f noise, settling,
  and no windup on unnamed outputs.
- Through-hole op-amp preamp and Eurorack transistor ladder VCF examples.
- `edit sch` places and wires every unit of a multi-unit part.
- `own_voltage` on a net class, for nets that ride together.
- Slot widths are checked in footprints and by `library verify`.
- An optional topology stage in `layout`.
- `layout` reports progress on stderr, and sims show their solver stages.
- The icon is embedded in the Windows binary.
- `library fill` pins a missing datasheet and 3D model from the symbol's URL, the distributors,
  KiCad and EasyEDA. `--like` takes the EasyEDA model of a part in the same package.
- `library set --symbol` and `--footprint` swap a part's symbol or footprint.
- `library intake` adds the parts in a distributor bag to your own stock from its 2D barcode
  (DigiKey, Mouser, LCSC). Own stock and a shelf bin are recorded per part and subtracted from
  what needs ordering.
- `library assets` searches every source for a symbol, footprint, 3D model or datasheet:
  the KiCad libraries, EasyEDA, and the distributors. A source is one `AssetSource` impl.
- `library add --model easyeda:CODE` takes a model found by that search.
- A library tab in the viewer, with an on-shelf filter, footprint, 3D and symbol previews,
  and fix match and add part dialogs. Add part searches each of the four assets and previews
  the part beside the form.
- `assemble` and an assembly tab in the viewer step through the hand assembly groups of a
  layout.
- `edit board domain` and `barrier`, `edit sch remove net`, and globs in keepout nets.
- A `ground` key on circuit sims.
- `place` reports the parts it leaves off the board.

### Changed
- `layout` prints the detail router's grid size and a count of nets searched every 10 s, so a long detail stage shows it is working.
- The viewer's layout editor starts with no tool, so a drag pans; `select` is a toggle (key S)
  a tab beside `pan`, `route` and `via`, and front/back, free/snap and board/parts are tabs too.
- Tracks route to pads by the footprint's clearance, which holds inside the courtyard, and
  waivers cover pairs.
- The placer pulls bridging passives from both pins, keeps isolation domains on their side, and
  uses the back of the board under through-hole parts.
- The 3D view renders with wgpu, and FDTD runs on the sims field engine.
- Hiding a copper layer shows the others.
- Farnell queries back off on its rate limit, datasheet links stay with their maker, and
  `library find` keeps makers apart.

### Fixed
- `layout` detail is twice as fast on a large board (ubench `main`, 41 min to 19 min): a net's remaining pads are no longer searched again once one is known unreachable, and the soft-overlap map is built in runs.
- `layout` detail no longer stalls on a connection longer than one search window (ubench `main`), and holds its soft-overlap map in runs: 18 GB instead of over 50 GB on that board.
- `layout` detail no longer searches for a pad with no legal exit, which on a crowded board ran each search to the end of its window. It fails the connection at once.
- The 3d button in the viewer works again; it shared a widget id with the route tool button.
- Commas in `edit board` descriptions are kept.
- Holes and fiducials no longer warn about a missing pin, and KiCad MP pads need no symbol pin.
- Refilling zones keeps the plan's end marker, and a plan section with no end marker is refused.
- `edit sch` refuses a file that does not load, and tidies pin lists.
- `layout` places parts that have no footprint entry.
- A part a distributor lists as `NO_LONGER_MANUFACTURED` or not recommended is no longer treated
  as active, so `library find` and `library add` agree on stock.
- A BJT or MOSFET block reads its polarity from the symbol's description and keywords too, so an
  `MMBT3906` with no "PNP" in its value simulates as a PNP.
- Loading a project is three times faster (ubench `hardware` from 25 s to 8 s): the schematic
  wire search steers toward its targets and silk label spots are searched on every core, with
  the same wires and the same findings.
- `library use` writes all of a part's files or none.
- `library add` points the symbol's datasheet at the pinned one.
- A footprint's 3D model that KiCad lacks is also looked for in Espressif's kicad-libraries, and
  a `--model` that cannot be found says which model replaced it.

### Changed
- egui and eframe 0.37, which keeps the window running on Wayland when its workspace is hidden.

## [0.3.0] - 2026-10-12

### Added
- `route` runs a negotiated detail router, with coupled pairs and via budgets. A pair's
  `max_uncoupled` defaults to 20% of its length.
- ERC by pin type.
- Analog circuit simulation.
- `datasheet` with a shared cache, a parts library with stock snapshots, and DigiKey beside
  Farnell (#12, #13, #14). `library find` looks in the library first, then at stocked parts.
  EasyEDA models and LCSC numbers come into the library.
- Placement rules for power, protection, feedback loops, sheets and board edges, thermal mounts,
  and model heights for the placer.
- Routing keepouts, per-finding DRC waivers, and a dangling via check.
- Fab notes for IPC class, hole tolerance, pads and marking.
- Zone and cutout outlines from point lists, `uncutout`, and one tie via per pour island.
- An open button in the viewer, and net names throughout `show pcb`.
- When a 3D model is missing the nearest KiCad body is used, and vendor models are fitted to the
  footprint by its pads.
- Board design practice for the agent skill, in `practice.md`.

### Changed
- The 3D view uses the egui_bench viewer.
- Routing steers away from filled and plugged vias.

### Fixed
- `tie` skips pads already joined to the plane (#9), stacked pads of one contact are not
  overlaps (#10), and locked parts stay obstacles (#11).
- Silk is checked again after the last label pass.
- Footprint holes inside their own pad must be filled.
- Imported pads that reach the board edge are marked.

## [0.2.0] - 2026-10-08

### Added
- One set of copper rules for DRC and for every tool that adds copper: route, tie, test points,
  fanout, stitching, tune, neck and the placer all keep to it, through keepouts and per-layer
  green zones.
- Isolation domains, barriers, creepage and spark gap footprints, with routing kept off the
  barriers.
- Net class voltages set spacing, with supplies, rails and ratings. Every net class needs one.
- Logic levels, STEP export, and NPTH clearance when routing.
- Parts turn to face their connections and are placed on the back, BGA decoupling included.
- Pin pours for runs of same-net pins, signal segments on plane layers, and plane cuts that give
  way to critical tracks.
- `layout --search` over engine settings, a beam search over engine stages, and a smallest-board
  search.
- A back view in the 2D layout, focused renders with rulers and crop, and the board title in the
  silk. The 3D view zooms toward the pointer and reloads changed models.
- Named batch edits and an MCP edit tool.
- Order sheets and a BOM cost table.
- The build hash in `--version`.

### Changed
- Routing uses fewer vias and retries nets that failed.
- The place stage is faster.

### Fixed
- Pour islands cut off from their net are dropped, and every open net is repaired after finish.
- Fanout vias fit inside their pad and skip pins beside a bigger same-net pad.
- Routes end on pad centres (#5) and price inner pours of other nets (#1). Test pads stub
  straight to copper (#2). `show` carries map and channel readings (#3). `untrack` takes only its
  net or span (#4). Touching pads of one net are one terminal (#6). Bottom parts are placed on
  the bottom (#7). Hole gaps count slots (#8).
- Farnell parsing, and a repeated `--field` keeps every value.

## [0.1.0] - 2026-10-06

First release.

### Added
- Designs as plain TOML: board specs with stackup, fab rules, vias and net classes, schematic
  symbols, footprints, schematics, layouts and FDTD simulations.
- `check` for the whole project: stackup, impedance and current per net class and layer,
  connectivity and clearance, exiting 1 on errors.
- `agentee edit` for schematics, layouts and board specs, keeping the file's comments and layout,
  one command at a time or a list at once.
- KiCad symbol and footprint import and search, and KiCad 3D model download.
- Impedance and trace width calculators, a GPU field solver for trace cross-sections, and a GPU
  3D FDTD that writes S-parameters as JSON and Touchstone.
- Zone fill, ground and supply ties, autorouting, and `agentee layout`, an engine that places
  and routes a board.
- A live viewer that reloads on save, with hand placement, routing and vias saved back into the
  TOML, and a 3D view. `render` writes the same picture as a PNG.
- An MCP server and an agent skill.
- Demo, LNA, HDI and HackRF Pro examples.

[Unreleased]: https://github.com/v0l/agentee/compare/v0.6.0...HEAD
[0.6.0]: https://github.com/v0l/agentee/compare/v0.5.0...v0.6.0
[0.5.0]: https://github.com/v0l/agentee/compare/v0.4.1...v0.5.0
[0.4.1]: https://github.com/v0l/agentee/compare/v0.4.0...v0.4.1
[0.4.0]: https://github.com/v0l/agentee/compare/v0.3.0...v0.4.0
[0.3.0]: https://github.com/v0l/agentee/compare/v0.2.0...v0.3.0
[0.2.0]: https://github.com/v0l/agentee/compare/v0.1.0...v0.2.0
[0.1.0]: https://github.com/v0l/agentee/releases/tag/v0.1.0
