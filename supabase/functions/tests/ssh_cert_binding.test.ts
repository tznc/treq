// SSH certificates and the managed sshd (ssh-cert.ts, ssh-vm-config.ts,
// managed-sshd.ts): a certificate is valid OpenSSH, grants a pty and no
// forwarding, and a machine set up now only takes certificates naming its
// own instance (AuthorizedPrincipalsFile), not every certificate for `treq`.
//
// Run with: `deno test supabase/functions/tests/ssh_cert_binding.test.ts`

import { assert, assertEquals, assertThrows } from "https://deno.land/std@0.224.0/assert/mod.ts";
import { issueEd25519UserCertificate } from "../_shared/remote/ssh-cert.ts";
import { base64Decode, SshReader } from "../_shared/remote/ssh-wire.ts";
import {
  installPrincipalsCommand,
  installSshdCommand,
  MANAGED_SSHD_SERVICE_NAME,
  SSH_PRINCIPALS_FILE,
} from "../_shared/remote/ssh-vm-config.ts";
import { provisionManagedSshd } from "../_shared/remote/managed-sshd.ts";
import { defined, fakeProvider } from "./helpers/remote_fakes.ts";

const INSTANCE = "0b9f5a3e-6f2c-4d1e-9a7b-3c2d1e0f9a8b";

/** The fields PROTOCOL.certkeys packs as lists of strings, read as OpenSSH does. */
function strings(bytes: Uint8Array): string[] {
  const reader = new SshReader(bytes);
  const out: string[] = [];
  while (reader.remaining > 0) out.push(reader.readUtf8String());
  return out;
}

async function certificate() {
  const kp = await crypto.subtle.generateKey({ name: "Ed25519" }, true, ["sign", "verify"]) as CryptoKeyPair;
  const pkcs8 = new Uint8Array(await crypto.subtle.exportKey("pkcs8", kp.privateKey));
  const issued = await issueEd25519UserCertificate({
    ca: { privateSeed: pkcs8.slice(-32), publicKey: new Uint8Array(await crypto.subtle.exportKey("raw", kp.publicKey)) },
    userPublicKey: new Uint8Array(32).fill(7),
    principals: ["treq", INSTANCE],
    serial: 1n,
    keyId: "treq:u1:inst",
    validAfter: new Date(0),
    validBefore: new Date(60_000),
  });
  const reader = new SshReader(base64Decode(defined(issued.certificateLine.split(" ")[1])));
  reader.readString(); // type
  reader.readString(); // nonce
  reader.readString(); // pk
  reader.readBytes(8); // serial
  reader.readUint32(); // cert type
  reader.readString(); // key id
  const principals = strings(reader.readString());
  reader.readBytes(16); // validity
  const critical = strings(reader.readString());
  const extensions = strings(reader.readString());
  return { principals, critical, extensions };
}

Deno.test("a certificate's principals are packed strings, as OpenSSH reads them", async () => {
  assertEquals((await certificate()).principals, ["treq", INSTANCE]);
});

Deno.test("a certificate grants a pty and no forwarding or user rc", async () => {
  const { critical, extensions } = await certificate();
  assertEquals(critical, []);
  // name, value pairs; every value is empty.
  assertEquals(extensions, ["permit-pty", ""]);
});

Deno.test("sshd takes only the instance's principal once the principals file is written", () => {
  const launcher = installSshdCommand()[2];
  assert(launcher.includes(`AuthorizedPrincipalsFile=${SSH_PRINCIPALS_FILE}`), launcher);
  // A machine whose file was never written keeps working as before.
  assert(launcher.includes(`[ -s ${SSH_PRINCIPALS_FILE} ]`), launcher);
});

Deno.test("the principals file holds the instance id, passed as an argument", () => {
  const [shell, flag, script, name, principal] = installPrincipalsCommand(INSTANCE);
  assertEquals([shell, flag, name, principal], ["/bin/sh", "-c", "treq-ssh-principals", INSTANCE]);
  assert(!defined(script).includes(INSTANCE));
  assertThrows(() => installPrincipalsCommand("x\nAuthorizedKeysFile /tmp"));
});

Deno.test("provisioning writes the principals file before sshd starts", async () => {
  const log: string[] = [];
  const provider = fakeProvider({
    execOnMachine: (_id, cmd) => {
      log.push(cmd[3] ?? cmd[2]?.split("\n").find((l) => l.startsWith("echo")) ?? "exec");
      return Promise.resolve({ exitCode: 0, stdout: "", stderr: "" });
    },
    ensureService: (_id, name) => {
      log.push(`start ${name}`);
      return Promise.resolve();
    },
  });
  await provisionManagedSshd(provider, "m1", "ssh-ed25519 AAAA ca", INSTANCE);
  assertEquals(log.slice(-2), ["treq-ssh-principals", `start ${MANAGED_SSHD_SERVICE_NAME}`]);
});
