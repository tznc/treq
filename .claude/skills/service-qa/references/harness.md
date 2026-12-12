# How the harness works

Part of the `service-qa` skill.

1. **Local stack** — `supabase start` (Makefile `make start`) brings up API
   `:54321`, DB `:54322`, Studio `:54323`, Inbucket `:54324`, and the local
   Edge runtime. `supabase db reset --local` applies
   `supabase/migrations/**` + `supabase/seed.sql`.
2. **Health gate** — `scripts/service-qa/health.ts` (loaded from
   `test/setup.service-qa.ts`) fails the run immediately if
   `127.0.0.1:54321` is down, with instructions to run
   `npm run service-qa:up`.
3. **Clients** — `getAnonClient()` / `getServiceClient()` read keys from
   `supabase status -o env` when available, falling back to the standard local
   demo JWTs (same anon key as `package.json` → `env.dev.supabase`).
4. **Seed helpers** — `createTestUser` (confirmed email/password user via Admin `createUser`),
   `signInWithEmailPassword`, `linkGithubRepo`. Profile rows are auto-created by `handle_new_user`.
   Edge Functions import `@supabase/supabase-js` from
   `supabase/functions/node_modules` (see `deno.json` import map); `service-qa:up`
   runs `npm install --prefix supabase/functions`.
   If the local Edge runtime cannot fetch `npm:` packages at all, run specs
   with `SERVICE_QA_NO_EDGE=1`. The health gate then skips the Edge warm-up,
   and `scripts/service-qa/stripe.ts` runs the `stripe-webhook` handler
   in-process against the same local database. Specs that call other Edge
   Functions still need a working runtime. The `billing-enforcement-*` specs
   call the gated functions' `lib.ts` handlers in-process for the same
   reason.
5. **Pro users** — `grantPro` / `endPro` in `scripts/service-qa/billing.ts`
   write a subscription through the webhook's billing functions, so has_pro
   and every Pro gate see a real row.
6. **`recordOutcome(name, { expectations, details })`** — writes
   `scripts/service-qa/.generated/<name>.json`. These are plain-English claims for the
   agent checklist in step 5 — complementary to the Jest `expect` calls,
   not a replacement.

`jest.service-qa.config.js` uses the **node** environment (not jsdom) and is
**excluded** from `npm test`, so the main suite stays runnable without Docker.
Specs import `describe`, `it`, `expect` and hooks from `@jest/globals`. Jest's
`expect` takes one argument: put any failure context (a response body, a
key) into the compared value, for example
`expect({ status: res.status, body: res.json }).toMatchObject({ status: 200 })`.
