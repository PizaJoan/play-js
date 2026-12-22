# rust-runjs

A desktop JavaScript and TypeScript playground for Windows and Linux. You type code, and the value of each line appears next to it.

It is an independent project inspired by [RunJS](https://runjs.app). It shares no code with RunJS and is not affiliated with it.

## Build it

You need Docker. This command builds both programs into `dist`:

	docker build --output dist .

- `dist/linux/rust-runjs` needs glibc 2.35 or later, OpenGL, and the CA certificates of the system for `https`.
- `dist/windows/rust-runjs.exe` is not signed, so antivirus software may quarantine it.

On Linux with Rust 1.98 or later and a C compiler, `cargo run --release` also works.

This command checks the formatting, runs Clippy, and runs the tests:

	docker build --target test .

The icon is `assets/icon.svg`. After you change it, this command makes `icon.png` and `icon.ico` again:

	docker build --target icon --output assets .

## What it does

- Runs your code 250 ms after you stop typing. **Settings** can turn this off.
- Shows the value of each top-level expression, `console` output, and uncaught errors, each with its source line.
- Stops code that runs for 5 seconds without a pause, or that prints 10,000 results. **Settings** can change the time limit.
- Sends HTTP requests with `fetch`, at most 6 at a time.
- Keeps your tabs, unsaved text, and settings after a restart.
- Opens the files you name on the command line.

**Settings** (`Ctrl+,`) lists the keyboard shortcuts.

To keep the state in a file of your choice, set `RUST_RUNJS_STATE` to its path.

## Requests run again when you edit

Every run sends all its requests again, and with **Run as you type** on, every pause in your typing is a run. This includes `POST` and `DELETE` requests, and URLs that you have not finished typing. Before you write code that changes data on a server, turn off **Run as you type** in **Settings** and use `Ctrl+R`.

Stopping a run drops its waiting requests. It cannot take back a request that was already sent.

A request fails after 60 seconds, or when its response is larger than 50 MB. The time that code waits for a response does not count towards the time limit.

## What it does not do

The code runs in [QuickJS-ng](https://github.com/quickjs-ng/quickjs), not in V8. The language is the same, but some error messages differ from Chrome and Node.js.

These are missing:

- `import`, `require`, and npm packages
- `URL`, `TextEncoder`, and `Intl`
- `Request`, `FormData`, `AbortController`, and reading a response in parts
- the DOM and the Node.js modules
- JSX and decorators

TypeScript types are removed, not checked.

## Where things are

| Path | Contents |
| --- | --- |
| `src/compile.rs` | Finds the top-level expressions and removes the types, with oxc |
| `src/run.rs` | Runs a script on its own thread, with its limits |
| `src/fetch.rs` | Sends one HTTP request, with ureq |
| `src/prelude.js` | `console`, the timers, `fetch`, and `structuredClone` |
| `src/output.rs` | The values that a script sends to the window |
| `src/ui/` | The window, with egui |
| `assets/` | The icon. [Ferris](https://rustacean.net) is by Karen Rustad Tölva (CC0) |
| `build.rs` | Puts the icon in the Windows program |
| `tests/playground.rs` | JavaScript in, results out |
