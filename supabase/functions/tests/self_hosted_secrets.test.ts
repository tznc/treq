// The self-hosted bundle (supabase/docker) must not run with the public
// Supabase demo secrets, must not publish its ports beyond loopback, and
// verifies JWTs on Edge Functions by default.
//
// Run with: `deno test --allow-read --allow-write --allow-run=bash supabase/functions/tests/self_hosted_secrets.test.ts`

import { assert, assertEquals, assertMatch } from "https://deno.land/std@0.224.0/assert/mod.ts";

const DOCKER = new URL("../../docker/", import.meta.url);
const read = (name: string) => Deno.readTextFile(new URL(name, DOCKER));
const DEMO_JWT_SECRET = "super-secret-jwt-token-with-at-least-32-characters-long";
const DEMO_SERVICE_ROLE_KEY =
  "eyJhbGciOiJIUzI1NiIsInR5cCI6IkpXVCJ9.eyJpc3MiOiJzdXBhYmFzZS1kZW1vIiwicm9sZSI6InNlcnZpY2Vfcm9sZSIsImV4cCI6MTk4MzgxMjk5Nn0.EGIM96RAZx35lJzdJsyH-qQwv8Hdp7fsn3W0YpN81IU";

async function bash(script: string, env: Record<string, string> = {}) {
  const out = await new Deno.Command("bash", { args: ["-c", script], env, clearEnv: true }).output();
  const text = (b: Uint8Array) => new TextDecoder().decode(b);
  return { code: out.code, stdout: text(out.stdout), stderr: text(out.stderr) };
}

// Without PGHOST the entrypoint stops right after the secret checks, before
// it touches the machine; `timeout` stops one that got further.
async function entrypoint(env: Record<string, string>) {
  const path = new URL("entrypoint.sh", DOCKER).pathname;
  return await bash(`PATH=/usr/bin:/bin timeout 5 bash ${path}`, { ANON_KEY: "anon", ...env });
}

Deno.test("the entrypoint refuses the demo JWT secret, service key and Postgres password", async () => {
  const good = { POSTGRES_PASSWORD: "p".repeat(32), JWT_SECRET: "s".repeat(40), SERVICE_ROLE_KEY: "key" };
  for (const demo of [{ POSTGRES_PASSWORD: "postgres" }, { JWT_SECRET: DEMO_JWT_SECRET }, { SERVICE_ROLE_KEY: DEMO_SERVICE_ROLE_KEY }]) {
    const run = await entrypoint({ ...good, ...demo });
    assertEquals(run.code, 1, JSON.stringify(demo));
    assertMatch(run.stdout + run.stderr, /demo/);
  }
  const allowed = await entrypoint({ ...good, POSTGRES_PASSWORD: "postgres", TREQ_ALLOW_DEMO_SECRETS: "1" });
  assertMatch(allowed.stderr, /PGHOST is required/, "with the opt-in it gets past the secret checks");
});

Deno.test("generate-env.sh writes fresh secrets and keys signed with them, once", async () => {
  const dir = await Deno.makeTempDir();
  const script = new URL("generate-env.sh", DOCKER).pathname;
  const first = await bash(`bash ${script} ${dir}/.env`, { PATH: "/usr/bin:/bin" });
  assertEquals(first.code, 0, first.stderr);
  const env = Object.fromEntries(
    (await Deno.readTextFile(`${dir}/.env`)).split("\n").filter((l) => /^[A-Z_]+=/.test(l)).map((l) => {
      const i = l.indexOf("=");
      return [l.slice(0, i), l.slice(i + 1)];
    }),
  );
  assertMatch(env.POSTGRES_PASSWORD ?? "", /^[0-9a-f]{48}$/);
  assertMatch(env.JWT_SECRET ?? "", /^[0-9a-f]{64}$/);
  assertEquals(env.PGHOST, "db");
  assertEquals(env.VERIFY_JWT, "true");
  const key = await crypto.subtle.importKey(
    "raw",
    new TextEncoder().encode(env.JWT_SECRET),
    { name: "HMAC", hash: "SHA-256" },
    false,
    ["verify"],
  );
  for (const role of ["anon", "service_role"]) {
    const jwt = role === "anon" ? env.ANON_KEY : env.SERVICE_ROLE_KEY;
    const [h, p, s] = (jwt ?? "").split(".");
    const bytes = (b64: string) => Uint8Array.from(atob(b64.replace(/-/g, "+").replace(/_/g, "/")), (c) => c.charCodeAt(0));
    assert(await crypto.subtle.verify("HMAC", key, bytes(s ?? ""), new TextEncoder().encode(`${h}.${p}`)), role);
    assertEquals(JSON.parse(new TextDecoder().decode(bytes(p ?? ""))).role, role);
  }
  assertEquals(((await Deno.stat(`${dir}/.env`)).mode ?? 0o777) & 0o077, 0);

  const before = await Deno.readTextFile(`${dir}/.env`);
  assertEquals((await bash(`bash ${script} ${dir}/.env`, { PATH: "/usr/bin:/bin" })).code, 0);
  assertEquals(await Deno.readTextFile(`${dir}/.env`), before);
  await Deno.remove(dir, { recursive: true });
});

Deno.test("compose publishes ports on loopback only and loads .env, not the example", async () => {
  for (const file of ["docker-compose.yml", "docker-compose.test.yml"]) {
    const ports = [...(await read(file)).matchAll(/^\s+- "([^"]+:\d+)"$/gm)].map((m) => m[1] ?? "");
    assert(ports.length > 0, file);
    for (const port of ports) assert(port.startsWith("127.0.0.1:"), `${file}: ${port}`);
  }
  const compose = await read("docker-compose.yml");
  assert(!compose.includes(".env.example"));
  assert(!compose.includes(DEMO_JWT_SECRET));
  assert(!(await read(".env.example")).includes(DEMO_JWT_SECRET));
});

Deno.test("Edge Functions verify JWTs unless config.toml exempts the function", async () => {
  assertMatch(await read("Dockerfile"), /VERIFY_JWT=true/);
  assertMatch(await read("entrypoint.sh"), /VERIFY_JWT="\$\{VERIFY_JWT:-true\}"/);
  assert(!(await read("docker-compose.yml")).includes('VERIFY_JWT: "false"'));
  const config = await Deno.readTextFile(new URL("../../config.toml", import.meta.url));
  const exempt = [...config.matchAll(/^\[functions\.([a-z0-9-]+)\]\n(?:#.*\n)*verify_jwt = false$/gm)].map((m) => m[1]);
  const skip = (await read("edge-main/index.ts")).match(/const SKIP_JWT = new Set\(\[([^\]]*)\]\)/)?.[1] ?? "";
  assertEquals(skip.split(",").map((s) => s.trim().replaceAll('"', "")).filter(Boolean).sort(), exempt.sort());
});

Deno.test("role passwords reach Postgres as a psql variable, not spliced into SQL", async () => {
  const entry = await read("entrypoint.sh");
  assert(!/password '\$\{POSTGRES_PASSWORD\}'/.test(entry));
  assertMatch(entry, /password :'pw'/);
});
