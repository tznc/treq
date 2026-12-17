// Completes the GitHub App installation flow: verifies the single-use intent
// state belongs to the authenticated user, exchanges GitHub's OAuth `code`
// and checks the installation is in that GitHub user's installations,
// confirms the installation exists on GitHub via app-level auth, links it,
// and consumes the intent. Requires Pro. The logic lives in lib.ts.
//
// A browser-supplied installation_id alone never determines ownership.
//
// Env: GITHUB_APP_CLIENT_ID and GITHUB_APP_CLIENT_SECRET (the App's OAuth
// client), GITHUB_APP_ID and GITHUB_APP_PRIVATE_KEY_BASE64 (app-level auth).
// The App must have "Request user authorization (OAuth) during
// installation" turned on, or every link fails with
// github_authorization_required.

import { userHasPro } from "../_shared/billing/entitlement.ts";
import { githubInstallationAccess } from "./github.ts";
import { completeInstallation, installationLinkStore } from "./lib.ts";
import { json } from "../_shared/http/json.ts";
import { postOnly, requireUser, serviceClient } from "../_shared/http/request.ts";
import { errorMessage } from "../_shared/error-message.ts";

Deno.serve(postOnly(async (req) => {
  const auth = await requireUser(req);
  if (auth instanceof Response) return auth;
  const { user } = auth;

  let body: unknown;
  try {
    body = await req.json();
  } catch {
    return json({ error: "Invalid JSON" }, 400);
  }

  const supabase = serviceClient();

  try {
    const result = await completeInstallation(body, {
      userId: user.id,
      hasPro: () => userHasPro(supabase, user.id),
      store: installationLinkStore(supabase),
      github: githubInstallationAccess({
        clientId: Deno.env.get("GITHUB_APP_CLIENT_ID") ?? "",
        clientSecret: Deno.env.get("GITHUB_APP_CLIENT_SECRET") ?? "",
      }),
    });
    return json(result.body, result.status);
  } catch (err) {
    console.error(
      "[complete-github-installation] failed:",
      errorMessage(err),
    );
    return json({ error: "Failed to complete installation" }, 500);
  }
}));
