// Unit tests for the exec-based pidfile supervisor (provider-http.ts),
// running its script in a local shell.
//
// Run with: `deno test supabase/functions/tests/pidfile_service.test.ts`

import { assertEquals, assertMatch, assertRejects } from "https://deno.land/std@0.224.0/assert/mod.ts";
import { ensurePidfileService } from "../_shared/remote/provider-http.ts";
import { ProviderError } from "../_shared/remote/provider.ts";

const text = new TextDecoder();

// Runs the supervisor's `sh -c <script>` here, in bash.
async function localExec(command: string[]) {
  const out = await new Deno.Command("bash", { args: command.slice(1) }).output();
  return { exitCode: out.code, stdout: text.decode(out.stdout), stderr: text.decode(out.stderr) };
}

Deno.test("a service that exits at start reports the end of its log", async () => {
  const dir = await Deno.makeTempDir();
  const err = await assertRejects(
    () => ensurePidfileService(localExec, "treq-sshd", { cmd: `${dir}/missing-launcher`, args: [] }, { vendor: "Boat", dir }),
    ProviderError,
  );
  assertMatch(err.message, /^Boat service treq-sshd failed to start: .*missing-launcher.*No such file or directory/s);
});

// Runs the script with /tmp/treq (the old pidfile directory) moved under `root`.
function execUnder(root: string) {
  return (command: string[]) => localExec([command[0] ?? "sh", "-c", (command[2] ?? "").replaceAll("/tmp/treq", `${root}/tmp/treq`)]);
}

// Through bash: the suite may run only bash and git.
function sleeper(): Deno.ChildProcess {
  return new Deno.Command("bash", { args: ["-c", "exec sleep 30"] }).spawn();
}

async function signal(pid: number, sig = "0"): Promise<boolean> {
  return (await new Deno.Command("bash", { args: ["-c", `kill -${sig} ${pid}`] }).output()).code === 0;
}

async function exists(path: string): Promise<boolean> {
  try {
    await Deno.stat(path);
    return true;
  } catch (err) {
    if (err instanceof Deno.errors.NotFound) return false;
    throw err;
  }
}

Deno.test("a service started from the old /tmp/treq pidfile is stopped before the new one starts", async () => {
  const root = await Deno.makeTempDir();
  const old = sleeper();
  await Deno.mkdir(`${root}/tmp/treq`, { recursive: true });
  await Deno.writeTextFile(`${root}/tmp/treq/svc.pid`, `${old.pid}\n`);

  await ensurePidfileService(execUnder(root), "svc", { cmd: "sleep", args: ["30"] }, { vendor: "E2B", dir: `${root}/run` });
  assertEquals((await old.status).signal, "SIGTERM");
  assertEquals(await exists(`${root}/tmp/treq/svc.pid`), false);
  const started = Number((await Deno.readTextFile(`${root}/run/svc.pid`)).trim());
  assertEquals(await signal(started), true);
  await signal(started, "TERM");
  await Deno.remove(root, { recursive: true });
});

Deno.test("an old /tmp/treq pidfile in a directory another user owns is ignored", async () => {
  const root = await Deno.makeTempDir();
  await Deno.mkdir(`${root}/tmp/treq`, { recursive: true });
  // Only root can give the directory another owner; others skip this test.
  if ((await new Deno.Command("bash", { args: ["-c", `chown $(($(id -u) + 1)) ${root}/tmp/treq`], stderr: "null" }).output()).code !== 0) return;
  const bystander = sleeper();
  await Deno.writeTextFile(`${root}/tmp/treq/svc.pid`, `${bystander.pid}\n`);

  await ensurePidfileService(execUnder(root), "svc", { cmd: "sleep", args: ["30"] }, { vendor: "E2B", dir: `${root}/run` });
  assertEquals(await signal(bystander.pid), true);
  await signal(bystander.pid, "TERM");
  await bystander.status;
  await signal(Number((await Deno.readTextFile(`${root}/run/svc.pid`)).trim()), "TERM");
  await Deno.remove(root, { recursive: true });
});
