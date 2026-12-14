# Try a sample gallery

Use a current Rust toolchain and Node 22. Run these commands from the repository root.

```sh
npm --prefix web ci
npm --prefix web run build
cargo xtask sample-event
cargo run -p photofinder --no-default-features -- --no-open --gallery-only --port 18470 --data-dir target/keepsake-sample
```

The sample uses the real server on this computer. It needs no face models, personal photos or public tunnel. If the sample directory already exists, choose another one with `cargo xtask sample-event target/another-sample` and use that path for `--data-dir`.

1. Open [the album](http://127.0.0.1:18471/e/sample/). Enter a test name. Select cards 01–05 and check the separate downloads. Select 01–06 and check the ZIP.
2. Open [the empty album](http://127.0.0.1:18471/e/empty/). Try adding files from `target/keepsake-sample/sample`. The two subfolders each contain a different picture called `duplicate.jpg`.
3. Open the folder URL printed by the generator. It should show only three cards.
4. Open [the dashboard](http://127.0.0.1:18470/admin/) to try moderation. Use a throwaway admin password. Gallery-only mode cannot index approved files.

To test the real upload and download routes with a fresh, temporary gallery, run these commands after building the web apps.

```sh
cargo build --locked --no-default-features -p photofinder -p xtask
cd web
npx playwright install chromium
npm run test:sample -w e2e
cd ..
```
 For more tests, see [Building from source](docs/guide/building-from-source.md#tests-and-coverage).

Stop Keepsake with Ctrl+C. Delete only the sample directory you created when you are done. It contains any photos you added during the test.

## Report a problem

Include your operating system, browser, Keepsake version, what you tried and what happened. For example, “On Android Chrome, I picked cards 01–06 and the ZIP was missing card 04.”

Keep real names, addresses, tokens, QR codes, private photos and databases out of public issues. For a security problem, [report the vulnerability privately](https://github.com/foxy17/keepsake/security/advisories/new). Use the sample album to show what went wrong.
