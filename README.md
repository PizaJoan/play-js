# rust-runjs

A desktop JavaScript and TypeScript playground for Windows and Linux. You type code, and the value of each line appears below it or next to it.

It is an independent project inspired by [RunJS](https://runjs.app). It shares no code with RunJS and is not affiliated with it.

## Build it

You need Docker. Each script builds one program:

	scripts/build-linux.sh       # dist/linux/rust-runjs
	scripts\build-windows.bat    # dist\windows\rust-runjs.exe

On Windows, run `build-linux.sh` in Git Bash. On Linux, build the Windows program with this command:

	docker build --file docker/windows.Dockerfile --output dist/windows .

- The Linux program needs glibc 2.35 or later, `libxkbcommon-x11`, a driver for Vulkan or OpenGL, and the CA certificates of the system for `https`. It works on Wayland and X11.
- The Windows program is not signed, so antivirus software may quarantine it.

On Linux with Rust 1.98 or later, a C compiler, and the `-dev` packages that `docker/linux.Dockerfile` installs, `cargo run --release` also works.

This command checks the formatting, runs Clippy, and runs the tests:

	docker build --file docker/linux.Dockerfile --target test .

The icon is `assets/icon.svg`. After you change it, this command makes `icon.png` and `icon.ico` again:

	docker build --file docker/icon.Dockerfile --output assets .

## What it does

- Runs your code 250 ms after you stop typing. **Settings** can turn this off.
- Shows the value of each top-level expression, `console` output, and uncaught errors, each with its source line.
- Stops code that runs for 5 seconds without a pause, or that prints 10,000 results. **Settings** can change the time limit.
- Sends HTTP requests with `fetch`, at most 6 at a time.
- Keeps your tabs, unsaved text, and settings after a restart.
- Opens the files you name on the command line.

`Ctrl+K` finds open code, commands, and themes by name. **Settings** (`Ctrl+,`) lists the keyboard shortcuts.

To keep the state in a file of your choice, set `RUST_RUNJS_STATE` to its path.

## Change how it looks

**Settings** > **Appearance** has the themes, the code font, the text size, the line spacing, and the corners. `Ctrl+J` moves the results between the bottom and the right side.

- Light themes: Tile and Coral.
- Dark themes: Basalt, Harbor, Slate, and Contrast. Each of them can take its code colours from Dracula, Nord, Tokyo Night, Catppuccin Mocha, One Dark, Gruvbox, Rosé Pine, or Night Owl.

To make your own theme, choose the one that is closest and press **Copy the current theme to a file**. The app uses the copy from then on, and shows your changes when you save the file:

	{
	  "name": "Midnight",
	  "base": "Basalt",
	  "colors": { "sheet": "#10131A", "accent": "#7FD1FF" },
	  "syntax": { "keyword": "#C79BFF" }
	}

`base` is one of the themes above, and it decides whether yours is light or dark. A colour that you leave out comes from the base. The files are in `~/.local/share/rust-runjs/themes` on Linux and in `%APPDATA%\rust-runjs\data\themes` on Windows.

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
| `src/ui/` | The window, with [gpui-kit](https://crates.io/crates/gpui-kit) |
| `assets/` | The icon and the fonts. [Ferris](https://rustacean.net) is by Karen Rustad Tölva (CC0). Red Hat Mono and Red Hat Text are under the [Open Font License](assets/fonts/OFL.txt) |
| `build.rs` | Puts the icon in the Windows program |
| `docker/`, `scripts/` | Build the programs |
| `tests/playground.rs` | JavaScript in, results out |
