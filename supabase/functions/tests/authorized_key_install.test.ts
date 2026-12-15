// install_authorized_key (ssh-vm-config.ts) runs as root, or as a user with
// sudo, on the machine. The key line is the user's own input, so the
// script must never let the shell read it: this runs the generated script
// against a scratch home with the audit's proof of concept (C-7).
//
// Run with: `deno test supabase/functions/tests/authorized_key_install.test.ts`

import { assert, assertEquals, assertRejects } from "https://deno.land/std@0.224.0/assert/mod.ts";
import { parseOpenSshPublicKey, UnsupportedKeyError } from "../_shared/remote/ssh-keys.ts";
import { base64Encode } from "../_shared/remote/ssh-wire.ts";
import { installAuthorizedKeyCommand } from "../_shared/remote/ssh-vm-config.ts";
import { defined } from "./helpers/remote_fakes.ts";

// A well-formed ed25519 blob: string "ssh-ed25519", string <32 zero bytes>.
const BLOB = base64Encode(
  new Uint8Array([0, 0, 0, 11, ...new TextEncoder().encode("ssh-ed25519"), 0, 0, 0, 32, ...new Uint8Array(32)]),
);

async function runInstall(command: string[], dir: string) {
  const [, , script, ...args] = command;
  const local = defined(script).replaceAll("/home/treq", `${dir}/home`);
  const out = await new Deno.Command("bash", { args: ["-c", local, ...args] }).output();
  assertEquals(out.code, 0, new TextDecoder().decode(out.stderr));
  return await Deno.readTextFile(`${dir}/home/.ssh/authorized_keys`);
}

Deno.test("a key comment cannot run commands, and only the key itself is installed", async () => {
  const dir = await Deno.makeTempDir();
  const line = `ssh-ed25519 ${BLOB} x$(touch ${dir}/INJECTED)y\`touch ${dir}/INJECTED\``;
  const parsed = await parseOpenSshPublicKey(line);
  const installed = await runInstall(installAuthorizedKeyCommand(parsed), dir);
  const injected = await Deno.stat(`${dir}/INJECTED`).then(() => true, () => false);
  assert(!injected, "the comment ran as a command");
  assertEquals(installed, `# treq-client-key:${parsed.fingerprintSha256}\nssh-ed25519 ${BLOB}\n`);
  await Deno.remove(dir, { recursive: true });
});

Deno.test("a second install of the same key adds nothing", async () => {
  const dir = await Deno.makeTempDir();
  const parsed = await parseOpenSshPublicKey(`ssh-ed25519 ${BLOB} laptop`);
  await runInstall(installAuthorizedKeyCommand(parsed), dir);
  assertEquals(
    await runInstall(installAuthorizedKeyCommand(parsed), dir),
    `# treq-client-key:${parsed.fingerprintSha256}\nssh-ed25519 ${BLOB}\n`,
  );
  await Deno.remove(dir, { recursive: true });
});

Deno.test("a key whose algorithm name is not a plain word is refused", async () => {
  const blob = base64Encode(new Uint8Array([0, 0, 0, 5, ...new TextEncoder().encode("$(id)")]));
  await assertRejects(() => parseOpenSshPublicKey(`$(id) ${blob}`), UnsupportedKeyError);
});
