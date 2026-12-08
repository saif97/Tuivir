# PROTOTYPE: Resource profiling view

Throwaway work. It lives only on the `prototype/profiling-tui` branch and must not be merged into `master`.

**Question:** what should a btop-style live profiling view for a Resource look like in Tuivir, and can every Provider feed it?

**Status:** deferred. The design is promising. Feeding it from every Provider is harder than it looks (see Feasibility).

## Run it

```sh
cargo run --example prototype_profiling                  # ←/→ variant · ↑/↓ resource · g braille/smooth charts · q quit
cargo run --example prototype_profiling -- --variant D   # start on a variant (A–D)
```

The example uses fake, animated data. It does not touch any Provider.

## Variants

| Key | Name | Idea |
| --- | --- | --- |
| A | Cockpit | One Resource, dense btop-like panels: hero CPU, per-core small multiples, memory, mirrored net/disk, ranked processes with history |
| B | Fleet | Every Resource as a row of live sparklines; selected row unfolds into CPU chart and per-core heat |
| C | Inside Tuivir | Same data as a Stats Detail View Tab in the existing shell |
| D | Spectrum | Every signal as an inferno heat stripe over time, plus a fleet-wide CPU pulse |

![A](A-cockpit.png)
![B](B-fleet.png)
![C](C-inside-tuivir.png)
![D](D-spectrum.png)

## Rendering techniques worth keeping

All of these live in `examples/prototype_profiling.rs`:

- **Area charts:** smooth eighth-block columns. Each row's colour depends only on its height, so neighbouring columns don't leave seams. The fill fades into the background toward the floor and has a bright crest cell. Braille is the alternative, toggled with `g`.
- **Mirrored charts:** rx draws up from the midline and tx draws down. A partial cell below the midline is drawn by swapping fg and bg on a lower-eighth glyph.
- **Gauges:** thin `━`/`╸` line gauges, coloured by position along the gauge. Smooth `▏…█` bars are kept for stacked memory.
- **Heat stripes:** `▀` with a background gap. Two samples are averaged per column, with gamma 0.6 so low values stay visible.
- **Big digits:** a 3×5 font drawn with half blocks, using a gradient or a colour picked by magnitude.
- **Polish:**
  - Border glow fades out from the panel title.
  - btop-style process rows fade with rank.
  - glances-style alert pill for hot values.
  - Faint `▁` floor wherever there is no data.
  - Displayed numbers are averaged over the last 4 samples so they don't flicker.
  - 0.45 s cubic-out grow-in after every switch.

## Seeing the TUI without a terminal

`--cells DIR [--size WxH]` dumps each variant's cell buffer. `termshot.py` rasterises those dumps to PNG the way GPU terminals draw them: blocks, braille and box drawing are drawn geometrically, and text uses DejaVu Sans Mono.

```sh
cargo run --example prototype_profiling -- --cells /tmp/shots --size 160x48
uv venv /tmp/ts && uv pip install --python /tmp/ts/bin/python pillow
TERMSHOT_FONTS=/usr/share/fonts/truetype/dejavu /tmp/ts/bin/python docs/prototypes/profiling/termshot.py /tmp/shots/*.cells
```

This loop is how the variants were iterated. It is reusable for any ratatui screen.

## Feasibility (investigated 2026-12-08)

Docker, Incus containers and Incus VMs were verified live on the sandbox. Docker Sandbox, Tart and Apple Container come from docs only: `sbx` was not signed in and no macOS host was available.

✅ native · 🟡 partial, or only by running a command inside the guest ("exec") · ❌ unavailable

| | CPU total | Per-core | Memory | Net | Disk | Top procs |
|---|---|---|---|---|---|---|
| Docker | ✅ Engine API | ❌ cgroup v2 | ✅ API (CLI has no cache) | ✅ | ✅ | 🟡 `docker top` (lifetime %) |
| Incus container | ✅ `incus query …/state` | ❌ host cores only | ✅ + 🟡 cache via exec | ✅ | 🟡 exec `io.stat` | 🟡 exec `/proc` scan |
| Incus VM | 🟡 exec (`state` gives -1) | 🟡 exec | ✅ | ✅ | 🟡 exec | 🟡 exec |
| Docker Sandbox | 🟡 `sbx exec` | 🟡 | 🟡 | 🟡 | 🟡 | 🟡 |
| Tart | 🟡 `tart exec` (guest agent) or host process | 🟡 Linux guests only | 🟡 | 🟡 | 🟡 | 🟡 |
| Apple Container | ✅ `container stats --format json` | 🟡 exec | ✅ | ✅ | ✅ | 🟡 exec |

Notes:

- **Docker:**
  - `docker stats --no-stream` blocks about 1 s per call and returns humanized strings.
  - The streaming form wraps every frame in ANSI clear-screen codes.
  - Cheap raw counters come only from the Engine API: `GET /containers/{id}/stats?stream=false&one-shot=true`, about 5 ms. Using it breaks Tuivir's CLI-only Provider model, and remote contexts would need their own resolution.
  - `docker top <c> -eo pid,comm,pcpu,rss` takes about 14 ms and works on distroless images. Its `pcpu` is a lifetime average, so live % needs a counter diff.
- **Incus:**
  - `incus query /1.0/instances/<n>/state` takes about 16 ms and returns a cumulative CPU ns counter plus memory and per-NIC counters. Its `disk` field is empty.
  - `/1.0/metrics` is cached for about 8 s, so it can't drive a 1 Hz view.
  - Inside a container, `/proc/stat` lists only the cpuset cores, but with host-wide counts.
  - BusyBox `ps` has no `pcpu`, so scan `/proc/[0-9]*/stat` and diff `utime+stime`.
  - On VMs, `incus exec … cat /proc/stat` gives a true per-vCPU view in about 61 ms. A full process scan takes about 78 ms.
  - Without incus-agent there is no exec. The only fallback is the host-side qemu process, and its threads can't be mapped to vCPUs.
- **Docker Sandbox:** has no stats command. `sbx tui` uses an undocumented `sandboxd.sock`. `sbx exec` starts a stopped sandbox, so only poll sandboxes that are running.
- **Tart:** macOS guests have no `/proc`, so they need a second parser (`top -l`, `vm_stat`, `netstat -ib`, `iostat`).
- **Apple Container:** Tuivir's `StatsRow` already parses `container stats --format json`.

Verdict:

- **Common denominator:** vCPU count, memory limit, uptime, total CPU %, memory used, and net/disk throughput.
- **What degrades:** per-core is only real for VM-backed Resources. Processes come from one portable guest `/proc` sampler, which needs `sh` and `cat` in the guest.
- **Main risks:**
  - Running a command inside the guest every second: 30–80 ms locally, unknown over remotes, `sbx` and `tart`.
  - `CliRunner` in `src/infrastructure/process.rs` can only capture processes that have finished, so there is no streaming support.
  - The three Providers above are unverified.

Suggested path if picked up: ship **B (Fleet)** first, because it only needs total CPU, memory and net, the cheapest data everywhere. Sample every 1–2 s. Add the guest sampler and per-core data for VMs afterwards. Decide up front whether Docker may use the Engine API.
