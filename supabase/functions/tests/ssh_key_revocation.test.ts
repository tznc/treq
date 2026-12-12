// Revoking a client key on a running machine (ssh-vm-config.ts
// revokeKeyCommand): the key leaves authorized_keys and joins sshd's
// RevokedKeys, so neither the key nor a certificate for it logs in, through
// whichever key_id a client hands the relay. Runs the generated script
// against a scratch directory.
//
// Run with: `deno test supabase/functions/tests/ssh_key_revocation.test.ts`

import { assert, assertEquals, assertRejects } from "https://deno.land/std@0.224.0/assert/mod.ts";
import { revokeKeyOnRunningMachine } from "../_shared/remote/managed-sshd.ts";
import { defined, fakeProvider } from "./helpers/remote_fakes.ts";
import { parseOpenSshPublicKey } from "../_shared/remote/ssh-keys.ts";
import { base64Encode } from "../_shared/remote/ssh-wire.ts";
import {
  installPrincipalsCommand,
  installSshdCommand,
  removeAuthorizedKeyCommand,
  revokeKeyCommand,
  SSH_REVOKED_KEYS_FILE,
} from "../_shared/remote/ssh-vm-config.ts";

const blob = (fill: number) =>
  base64Encode(new Uint8Array([0, 0, 0, 11, ...new TextEncoder().encode("ssh-ed25519"), 0, 0, 0, 32, ...new Uint8Array(32).fill(fill)]));

async function run(command: string[], dir: string) {
  const [, , script, ...args] = command;
  // Without sudo, so a non-root runner's files stay its own.
  const local = defined(script)
    .replaceAll("/home/treq", `${dir}/home`)
    .replaceAll("/etc/treq", `${dir}/etc`)
    .replaceAll('SUDO="sudo -n"', 'SUDO=""');
  const out = await new Deno.Command("bash", { args: ["-c", local, ...args] }).output();
  assertEquals(out.code, 0, new TextDecoder().decode(out.stderr));
}

Deno.test("revoking a key removes it from authorized_keys and adds it to RevokedKeys, once", async () => {
  const dir = await Deno.makeTempDir();
  const revoked = await parseOpenSshPublicKey(`ssh-ed25519 ${blob(1)} stolen-laptop`);
  const kept = await parseOpenSshPublicKey(`ssh-ed25519 ${blob(2)}`);
  await Deno.mkdir(`${dir}/home/.ssh`, { recursive: true });
  const entry = (k: typeof kept, b: string) => `# treq-client-key:${k.fingerprintSha256}\nssh-ed25519 ${b}\n`;
  await Deno.writeTextFile(`${dir}/home/.ssh/authorized_keys`, entry(revoked, blob(1)) + entry(kept, blob(2)));
  await run(installPrincipalsCommand("inst"), dir);

  await run(revokeKeyCommand(revoked), dir);
  await run(revokeKeyCommand(revoked), dir);

  assertEquals(await Deno.readTextFile(`${dir}/home/.ssh/authorized_keys`), entry(kept, blob(2)));
  assertEquals(await Deno.readTextFile(`${dir}/etc/ssh_revoked_keys`), `ssh-ed25519 ${blob(1)}\n`);
  await Deno.remove(dir, { recursive: true });
});

Deno.test("sshd reads RevokedKeys when the file exists, which provisioning creates", () => {
  const launcher = installSshdCommand()[2];
  assert(launcher.includes(`[ -f ${SSH_REVOKED_KEYS_FILE} ]`), launcher);
  assert(launcher.includes(`RevokedKeys=${SSH_REVOKED_KEYS_FILE}`), launcher);
  assert(defined(installPrincipalsCommand("inst")[2]).includes(SSH_REVOKED_KEYS_FILE));
});

Deno.test("removing one key leaves the next entry's marker, so that key can be removed later", async () => {
  const dir = await Deno.makeTempDir();
  const a = await parseOpenSshPublicKey(`ssh-ed25519 ${blob(1)}`);
  const b = await parseOpenSshPublicKey(`ssh-ed25519 ${blob(2)}`);
  await Deno.mkdir(`${dir}/home/.ssh`, { recursive: true });
  const entry = (k: typeof a, n: number) => `# treq-client-key:${k.fingerprintSha256}\nssh-ed25519 ${blob(n)}\n`;
  await Deno.writeTextFile(`${dir}/home/.ssh/authorized_keys`, entry(a, 1) + entry(b, 2));

  await run(removeAuthorizedKeyCommand(a.fingerprintSha256), dir);
  assertEquals(await Deno.readTextFile(`${dir}/home/.ssh/authorized_keys`), entry(b, 2));
  await run(removeAuthorizedKeyCommand(b.fingerprintSha256), dir);
  assertEquals(await Deno.readTextFile(`${dir}/home/.ssh/authorized_keys`), "");
  await Deno.remove(dir, { recursive: true });
});

Deno.test("revoke runs on a running machine only, and reports a failed run", async () => {
  const calls: string[][] = [];
  let exitCode = 0;
  const provider = () =>
    fakeProvider({
      execOnMachine: (_id: string, command: string[]) => {
        calls.push(command);
        return Promise.resolve({ exitCode, stdout: "", stderr: "boom" });
      },
    });
  const line = `ssh-ed25519 ${blob(1)} laptop`;

  assertEquals(await revokeKeyOnRunningMachine({ providerResourceId: "m1", placementState: "suspended" }, provider, line), false);
  assertEquals(await revokeKeyOnRunningMachine({ providerResourceId: null, placementState: "ready" }, provider, line), false);
  assertEquals(calls.length, 0);

  assertEquals(await revokeKeyOnRunningMachine({ providerResourceId: "m1", placementState: "ready" }, provider, line), true);
  assertEquals(calls[0], revokeKeyCommand(await parseOpenSshPublicKey(line)));

  exitCode = 1;
  await assertRejects(() => revokeKeyOnRunningMachine({ providerResourceId: "m1", placementState: "ready" }, provider, line));
});
