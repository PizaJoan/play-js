# rust-runjs

A native JavaScript and TypeScript playground for Windows and Linux. There is no mobile version. `README.md` says what it does and which file does what.

It is inspired by RunJS, which is proprietary. Do not copy its code, text, or branding.

## Commands

Docker is enough. You do not need Rust on the host.

	# Formatting, Clippy, and all tests. Run this before you call a change done.
	docker build --file docker/linux.Dockerfile --target test .

	# The programs, into dist/. The first needs Git Bash on Windows, the second only runs on Windows.
	scripts/build-linux.sh
	scripts\build-windows.bat

	# Faster while you work. Build the image again after you change Cargo.toml or linux.Dockerfile.
	docker build --file docker/linux.Dockerfile --target base -t rust-runjs-dev .
	docker run --rm -v "${PWD}:/src" -v rust-runjs-target:/src/target rust-runjs-dev cargo test

In Git Bash on Windows, set `MSYS_NO_PATHCONV=1` before `docker run`.

## How a run works

`compile.rs` wraps each top-level expression in a call to a hidden global. `run.rs` runs the result on a new thread with a new QuickJS runtime. `prelude.js` turns values into JSON, `output.rs` reads that JSON, and `src/ui` draws it.

## The window

`src/ui` uses gpui-kit, which is gpui (`gpui_kit::*`) with a component library (`gpui_kit::component`). `app.rs` has the state and what each command does. The other files draw one part each, or are plain logic without drawing: `outline.rs`, `results.rs`, `editing.rs`, `highlight.rs`, `theme.rs`.

## Rules that are easy to break

- **Lines.** `compile.rs` never adds a line to the code. Line numbers in results depend on it.
- **Stop.** Dropping a `Run` is the only way to stop it. The script thread waits in one place, `Host::wait`, so anything new to wait for becomes a `Message`. Nothing joins the thread.
- **Two realms.** `prelude.js` runs apart from the user's code. Create objects, errors, and promises for the user with `realm.X`. When you inspect a value, never read its properties directly, because that can run a getter or a proxy trap.
- **Callbacks stay in JS.** A `Persistent` that outlives the runtime aborts the process.
- **JSON shapes.** `prelude.js` and the serde types in `output.rs` and `fetch.rs` have to change together.
- **One formatter.** The window, the clipboard, and the tests all use `Value::spans` or its `Display`.
- **Lines of results have one height.** `outline.rs` breaks them before they are drawn, with the width from `dock.rs`. On the right side they have to line up with the code, so the editor and the results share `Settings::line_height`.
- **Colours come from `Palette`.** `look.rs` is the only file that hands them to the toolkit. The tests in `theme.rs` check that every theme and every set of code colours can be read.
- **No `cx.notify()` while drawing.** gpui drops it. Use `cx.on_next_frame`.

## Tests

- `tests/playground.rs` runs JavaScript through `Run` and compares the results. Add engine tests there. `src/ui` has its own unit tests.
- End JavaScript statements with semicolons in tests and samples. A line that starts with `[`, `(`, or a backtick joins the line before it.
- Do not rely on tight timing. The tests run in parallel and slow down under load.
- Look at the real window after a change to the interface. In a container this takes Xvfb, xdotool, ImageMagick, a window manager such as xfwm4, `libxkbcommon-x11`, and Mesa's software driver for Vulkan. For Wayland, use a headless Sway with grim and wtype. Set `RUST_RUNJS_STATE` so that it does not touch your own session.

## Windows

The `.exe` is not signed, and antivirus software has quarantined it as a heuristic match. Do not try to get around that. `docker/windows.Dockerfile` compiles the shaders of gpui with vkd3d, because Microsoft's compiler only runs on Windows.

After a change to the interface, look at the `.exe` in Windows too. `dockurr/windows` installs a real Windows 11 in a container with KVM. Wine 11 does not run the `.exe`.

## Next

1. npm packages. This is the next feature, and the design is open. QuickJS has no Node.js modules, so one option is Node.js as a second engine.
2. `URL`, `TextEncoder`, and `AbortController`, which people expect next to `fetch`.
3. `Intl`, which QuickJS does not have.

Not tested yet: the system dialogs for open and save on Linux.
