import type React from "react";
import { useEffect, useState } from "react";
import { functionErrorMessage } from "../../../lib/billing";
import { proRequiredMessage } from "../../../lib/pro-required";
import { supabase } from "../../../lib/supabase";
import {
  CallbackFailed,
  CallbackLoading,
  CallbackSignIn,
  IntegrationCallbackPage,
  callbackStyles as styles,
} from "../../../components/IntegrationCallback";

type State =
  | "loading"
  | "success"
  | "choose_organization"
  | "error"
  | "needs_pro"
  | "unauthenticated";

function CallbackContent() {
  const [state, setState] = useState<State>("loading");
  const [message, setMessage] = useState("");

  useEffect(() => {
    const run = async () => {
      const params = new URLSearchParams(window.location.search);
      const installationId = params.get("installation_id");
      const installState = params.get("state");
      // GitHub adds `code` when the App requests user authorization during
      // installation. The function exchanges it to confirm the GitHub user
      // can access installation_id, and refuses without it.
      const code = params.get("code");

      if (!installationId) {
        setState("error");
        setMessage("No installation_id in URL.");
        return;
      }

      const {
        data: { session },
      } = await supabase.auth.getSession();

      if (!session) {
        setState("unauthenticated");
        setMessage(
          "Please sign in, then restart the installation from the dashboard."
        );
        return;
      }

      if (!installState) {
        // Returning from "manage access" on an already-linked installation:
        // there is nothing to link without a fresh install intent.
        window.location.href = "/dashboard?tab=integrations";
        return;
      }

      // Linking is completed server-side: the single-use state must match an
      // unexpired intent created by this user, and the installation must be
      // one the authorizing GitHub user can access.
      const { data, error } = await supabase.functions.invoke(
        "complete-github-installation",
        {
          body: {
            installation_id: parseInt(installationId, 10),
            state: installState,
            code,
          },
        }
      );

      const needsPro = await proRequiredMessage(error);
      if (needsPro) {
        setState("needs_pro");
        setMessage(needsPro);
        return;
      }
      if (error || data?.error) {
        setState("error");
        setMessage(
          data?.error ??
            (await functionErrorMessage(error, error?.message ?? "Unknown error"))
        );
        return;
      }

      // A GitHub organization's installation that no Treq organization owns
      // yet: an owner chooses one on the Account page.
      const chooseOrganization =
        data?.account_type === "Organization" && !data?.organization_id;
      setState(chooseOrganization ? "choose_organization" : "success");

      // Redirect to dashboard after a brief pause
      setTimeout(
        () => {
          window.location.href = chooseOrganization
            ? "/dashboard?tab=account"
            : "/dashboard?tab=integrations";
        },
        chooseOrganization ? 4000 : 2000
      );
    };

    run();
  }, []);

  return (
    <div style={styles.container}>
      {state === "loading" && <CallbackLoading text="Connecting GitHub App…" />}

      {state === "success" && (
        <>
          <div style={styles.icon}>✓</div>
          <p style={styles.text}>
            GitHub App connected successfully! Redirecting to your dashboard…
          </p>
        </>
      )}

      {state === "choose_organization" && (
        <>
          <div style={styles.icon}>✓</div>
          <p style={styles.text}>
            GitHub App connected. It belongs to a GitHub organization, so choose
            which Treq organization owns it by attaching it on the Account page.
            Until then it stays linked to your account.
          </p>
          <a href="/dashboard?tab=account" style={styles.link}>
            Go to Account
          </a>
        </>
      )}

      {state === "error" && <CallbackFailed message={message} />}

      {state === "needs_pro" && (
        <>
          <p style={styles.text}>{message}</p>
          <a href="/dashboard?tab=account" style={styles.link}>
            Upgrade to Pro
          </a>
        </>
      )}

      {state === "unauthenticated" && <CallbackSignIn what="the GitHub App" />}
    </div>
  );
}

export default function GitHubCallbackPage(): React.ReactNode {
  return (
    <IntegrationCallbackPage title="GitHub Integration" description="Connecting your GitHub App">
      {() => <CallbackContent />}
    </IntegrationCallbackPage>
  );
}
