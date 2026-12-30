// Self-hosted bundle boot scripts (supabase/docker): the migration ledger is
// closed to the API roles after every run, and prepare-network.sh leaves the
// host firewall alone unless asked. Both run against stub tools in PATH.
//
// Run with: `deno test --allow-read --allow-write --allow-run=bash supabase/functions/tests/self_hosted_bootstrap.test.ts`

import { assert, assertEquals, assertMatch } from "https://deno.land/std@0.224.0/assert/mod.ts";

const DOCKER = new URL("../../docker/", import.meta.url).pathname;

// A bin directory whose `names` log their arguments and stdin to `log`.
async function stubs(dir: string, names: string[]): Promise<string> {
  await Deno.mkdir(`${dir}/bin`, { recursive: true });
  for (const name of names) {
    await Deno.writeTextFile(
      `${dir}/bin/${name}`,
      `#!/bin/bash\n{ echo "${name} $*"; [ -t 0 ] || cat; } >> "${dir}/log"\n`,
      { mode: 0o755 },
    );
  }
  return `${dir}/bin:/usr/bin:/bin`;
}

async function bash(script: string, env: Record<string, string>) {
  const out = await new Deno.Command("bash", { args: ["-c", script], env, clearEnv: true, stdin: "null" }).output();
  return { code: out.code, stdout: new TextDecoder().decode(out.stdout) };
}

Deno.test("the migration ledger is closed to anon and authenticated after the migrations run", async () => {
  const dir = await Deno.makeTempDir();
  await Deno.mkdir(`${dir}/migrations`);
  await Deno.writeTextFile(`${dir}/migrations/008_public_grants.sql`, "grant all on all tables in schema public to anon;\n");
  const PATH = await stubs(dir, ["psql"]);

  const run = await bash(`bash ${DOCKER}apply-treq-migrations.sh`, { PATH, TREQ_MIGRATIONS_DIR: `${dir}/migrations` });
  assertEquals(run.code, 0);

  const log = await Deno.readTextFile(`${dir}/log`);
  const applied = log.indexOf("008_public_grants.sql");
  const closed = log.search(/revoke all on table public\._treq_schema_migrations from anon, authenticated/);
  assert(applied >= 0 && closed > applied, log);
  assertMatch(log, /alter table public\._treq_schema_migrations enable row level security/);
  await Deno.remove(dir, { recursive: true });
});

Deno.test("prepare-network.sh changes nothing on the host unless asked", async () => {
  const dir = await Deno.makeTempDir();
  const PATH = await stubs(dir, ["iptables", "sysctl"]);
  const run = await bash(`bash ${DOCKER}prepare-network.sh`, { PATH });
  assertEquals(run.code, 0);
  assertEquals(await Deno.readTextFile(`${dir}/log`).catch(() => ""), "");
  assertMatch(run.stdout, /TREQ_HOST_NETWORK_WORKAROUND=1/);
  await Deno.remove(dir, { recursive: true });
});
