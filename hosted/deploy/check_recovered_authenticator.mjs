// Read disposable ciphertext on stdin. Output is limited to pass/fail.
import {readFileSync} from "node:fs";
import {join} from "node:path";

const root = process.argv[2];
const read = file => readFileSync(join(root, "extension", file), "utf8");
const {subject, original, restored} = JSON.parse(readFileSync(0, "utf8"));
const {authenticator, authVault} = new Function(read("totp.js") + read("vault.js") +
  "\nreturn {authenticator, authVault};")();
globalThis.chrome = {runtime:{getURL:file => file}};
globalThis.fetch = async file => new Response(read(file));
new Function(read("lock.js"))();

async function code(phrase, encrypted) {
  const device = await pautofillLock.recoveryKey(phrase);
  const vaultKey = await authVault.vaultKey(device, subject);
  const [row] = await authVault.unseal(vaultKey, encrypted);
  const entry = await authenticator.parse(row.uri);
  if (entry.digits !== 8 || entry.period !== 45 || entry.key.algorithm.hash.name !== "SHA-256")
    throw Error("Authenticator settings changed.");
  return (await authenticator.generate(entry, 180000)).code;
}

const before = await code("abandon ".repeat(11) + "about", original);
const after = await code("abandon ".repeat(23) + "art", restored);
if (before !== after) throw Error("Recovered authenticator differs.");
