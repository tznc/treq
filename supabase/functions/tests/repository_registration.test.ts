// register_repository (repository-registration.ts): only the caller's own
// instance, only an https github.com URL, and a path that cannot become a
// command-line option on the machine.
//
// Run with: `deno test supabase/functions/tests/repository_registration.test.ts`

import { assertEquals } from "https://deno.land/std@0.224.0/assert/mod.ts";
import {
  handleRegisterRepository,
  type RepositoryRegistration,
} from "../_shared/remote/repository-registration.ts";

function deps(instance: { id: string; endpoint_id: string | null } | null = { id: "inst", endpoint_id: "ep" }) {
  const saved: RepositoryRegistration[] = [];
  return { saved, deps: { instance: () => Promise.resolve(instance), save: (r: RepositoryRegistration) => {
    saved.push(r);
    return Promise.resolve();
  } } };
}

const body = { instance_id: "inst", remote_path: "~/treq", remote_url: "https://github.com/Tznc/Treq" };

Deno.test("register_repository saves a GitHub repository on the instance's endpoint", async () => {
  const { saved, deps: d } = deps();
  const reply = await handleRegisterRepository(body, d);
  assertEquals(reply.status, 200);
  assertEquals(saved, [{
    endpointId: "ep",
    remotePath: "~/treq",
    remoteUrl: "https://github.com/tznc/treq.git",
    displayName: "tznc/treq",
  }]);
});

Deno.test("register_repository refuses another user's instance", async () => {
  const { saved, deps: d } = deps({ id: "mine", endpoint_id: "ep" });
  assertEquals((await handleRegisterRepository(body, d)).status, 404);
  const none = deps(null);
  assertEquals((await handleRegisterRepository(body, none.deps)).status, 404);
  assertEquals(saved.length + none.saved.length, 0);
});

Deno.test("register_repository refuses URLs and paths it would not pass to git clone", async () => {
  for (
    const bad of [
      { remote_url: "git@github.com:tznc/treq.git" },
      { remote_url: "ext::sh -c id" },
      { remote_url: "https://github.com/tznc/treq --upload-pack=id" },
      { remote_path: "--upload-pack=id" },
      { remote_path: "~/a\nb" },
      { remote_path: "" },
    ]
  ) {
    const { saved, deps: d } = deps();
    assertEquals((await handleRegisterRepository({ ...body, ...bad }, d)).status, 400, JSON.stringify(bad));
    assertEquals(saved, []);
  }
});
