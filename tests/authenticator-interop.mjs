// End-to-end check using the real pAutofill exporter and KeePassXC's TOTP implementation.
// Usage: node tests/authenticator-interop.mjs <pAutofill checkout> <keepassxc-cli> <pvault>
import { spawnSync } from "node:child_process";
import { mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";
import { webcrypto } from "node:crypto";

const [checkout, cli, pvault] = process.argv.slice(2);
if (!checkout || !cli || !pvault) throw Error("expected pAutofill checkout, keepassxc-cli and pvault paths");
const source = readFileSync(join(checkout, "extension/totp.js"), "utf8");
const { authenticator, portableTotpUri } = new Function("crypto", source +
  "\nreturn {authenticator, portableTotpUri};")(webcrypto);
const dir = mkdtempSync(join(tmpdir(), "pvault-otp-"));
const vault = join(dir, "base.kdbx");
const fixturePassword = "synthetic test vault";

// Feed dialoguer through a PTY. Suppress the terminal transcript on every path.
function interact(command, args, prompts) {
  const script = `log_user 0
set timeout 30
spawn -noecho {*}$argv
foreach prompt {${prompts.map(p => `{${p}}`).join(" ")}} {
    expect -exact $prompt {} timeout {exit 2} eof {exit 3}
    after 75
    send -- "${fixturePassword}\\r"
}
expect eof
exit [lindex [wait] 3]`;
  const result = spawnSync("expect", ["-f", "-", resolve(pvault), command, ...args], {
    input: script, stdio: ["pipe", "ignore", "ignore"], timeout: 60000,
  });
  if (result.status !== 0) throw Error("pVault CLI step failed: " + command);
}

try {
  interact("create", [vault], ["New vault password", "Confirm password"]);
  for (const [name, algorithm, digits, period] of [
    ["Default sample", "SHA1", 6, 30], ["Non-default sample", "SHA256", 7, 60],
  ]) {
    const alphabet = "ABCDEFGHIJKLMNOPQRSTUVWXYZ234567";
    const secret = Array.from(webcrypto.getRandomValues(new Uint8Array(32)), b => alphabet[b & 31]).join("");
    const setup = `otpauth://totp/${encodeURIComponent(name)}?secret=${secret}&algorithm=${algorithm}&digits=${digits}&period=${period}`;
    const nonPortable = await authenticator.parse(setup, false);
    let refused = false;
    try { await portableTotpUri(nonPortable); } catch (err) { refused = err.name === "InvalidAccessException" || err.name === "InvalidAccessError"; }
    if (!refused) throw Error("unexpected non-exportable key behavior");
    const entry = await authenticator.parse(setup, true);
    const exportFile = join(dir, "single.txt");
    writeFileSync(exportFile, (await portableTotpUri(entry)) + "\n", { mode: 0o600 });
    const output = join(dir, algorithm + ".kdbx");
    interact("copy-authenticator", [vault, "--export", exportFile, "--output", output], ["Vault password"]);

    // The CLI uses wall time. Discard a sample that straddles a time-step boundary.
    let matched = false;
    for (let attempt = 0; attempt < 3; attempt++) {
      const start = Date.now();
      const result = spawnSync(cli, ["show", "-q", "-t", output, name], {
        input: fixturePassword + "\n", encoding: "utf8", timeout: 30000,
      });
      const end = Date.now();
      if (result.status !== 0) throw Error("KeePassXC could not read imported authenticator");
      if (Math.floor(start / (period * 1000)) !== Math.floor(end / (period * 1000))) continue;
      const expected = (await authenticator.generate(entry, start)).code;
      matched = result.stdout.split(/\s+/).includes(expected) && expected.length === digits;
      break;
    }
    if (!matched) throw Error("TOTP parity check failed");
    console.log(`Passed ${algorithm}, ${digits} digits, ${period} seconds`);
  }
} finally {
  rmSync(dir, { recursive: true, force: true });
}
