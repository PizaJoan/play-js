# rust-runjs

A native JavaScript and TypeScript playground for Windows and Linux. There is no mobile version. `README.md` says what it does and which file does what.

It is inspired by RunJS, which is proprietary. Do not copy its code, text, or branding.

## Commands

Docker is enough. You do not need Rust on the host.

	# Formatting, Clippy, and all tests. Run this before you call a change done.
	docker build --target test .

	# Both programs, into dist/
	docker build --output dist .

	# Faster while you work. Build the image again after you change Cargo.toml.
	docker build --target base -t rust-runjs-dev .
	docker run --rm -v "${PWD}:/src" -v rust-runjs-target:/src/target rust-runjs-dev cargo test

In Git Bash on Windows, set `MSYS_NO_PATHCONV=1` before `docker run`.

## How a run works

`compile.rs` wraps each top-level expression in a call to a hidden global. `run.rs` runs the result on a new thread with a new QuickJS runtime. `prelude.js` turns values into JSON, `output.rs` reads that JSON, and `src/ui` draws it.

## Rules that are easy to break

- **Lines.** `compile.rs` never adds a line to the code. Line numbers in results depend on it.
- **Stop.** Dropping a `Run` is the only way to stop it. The script thread waits in one place, `Host::wait`, so anything new to wait for becomes a `Message`. Nothing joins the thread.
- **Two realms.** `prelude.js` runs apart from the user's code. Create objects, errors, and promises for the user with `realm.X`. When you inspect a value, never read its properties directly, because that can run a getter or a proxy trap.
- **Callbacks stay in JS.** A `Persistent` that outlives the runtime aborts the process.
- **JSON shapes.** `prelude.js` and the serde types in `output.rs` and `fetch.rs` have to change together.
- **One formatter.** The window, the clipboard, and the tests all use `Value::spans` or its `Display`.

## Tests

- `tests/playground.rs` runs JavaScript through `Run` and compares the results. Add engine tests there. `src/ui` has its own unit tests.
- End JavaScript statements with semicolons in tests and samples. A line that starts with `[`, `(`, or a backtick joins the line before it.
- Do not rely on tight timing. The tests run in parallel and slow down under load.
- Look at the real window after a change to the interface. Xvfb, xdotool, and ImageMagick work in a container.

## Windows

The `.exe` is not signed, and antivirus software has quarantined it as a heuristic match. Do not try to get around that. To test the `.exe` without Windows, use Wine 10 in a container. Wine 8 lacks a DLL that it needs.

## Next

1. npm packages. This is the next feature, and the design is open. QuickJS has no Node.js modules, so one option is Node.js as a second engine.
2. `URL`, `TextEncoder`, and `AbortController`, which people expect next to `fetch`.
3. `Intl`, which QuickJS does not have.

Not tested yet: the system dialogs for open and save, and Wayland.
