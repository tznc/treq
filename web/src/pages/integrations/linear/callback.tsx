import type React from "react";
import { useEffect, useState } from "react";
import { supabase } from "../../../lib/supabase";
import {
  CallbackFailed,
  CallbackLoading,
  CallbackSignIn,
  IntegrationCallbackPage,
  callbackStyles as styles,
} from "../../../components/IntegrationCallback";

type State = "loading" | "success" | "error" | "unauthenticated";

function CallbackContent() {
  const [state, setState] = useState<State>("loading");
  const [message, setMessage] = useState("");

  useEffect(() => {
    const run = async () => {
      const params = new URLSearchParams(window.location.search);
      const code = params.get("code");
      const callbackState = params.get("state");

      if (!code) {
        setState("error");
        setMessage("No authorization code in URL.");
        return;
      }

      const {
        data: { session },
      } = await supabase.auth.getSession();

      if (!session) {
        setState("unauthenticated");
        setMessage(
          "Please sign in, then restart the Linear connection from the dashboard."
        );
        return;
      }

      if (!callbackState) {
        setState("error");
        setMessage("No state parameter in URL.");
        return;
      }

      const { data, error } = await supabase.functions.invoke(
        "complete-linear-oauth",
        {
          body: {
            code,
            state: callbackState,
          },
        }
      );

      if (error || data?.error) {
        setState("error");
        setMessage(data?.error ?? error?.message ?? "Unknown error");
        return;
      }

      setState("success");
      setMessage(data?.workspace_name ?? "Linear");

      setTimeout(() => {
        window.location.href = "/dashboard?tab=integrations";
      }, 2000);
    };

    run();
  }, []);

  return (
    <div style={styles.container}>
      {state === "loading" && <CallbackLoading text="Connecting Linear…" />}

      {state === "success" && (
        <>
          <div style={styles.icon}>✓</div>
          <p style={styles.text}>
            Connected to Linear workspace: {message}. Redirecting to your dashboard…
          </p>
        </>
      )}

      {state === "error" && <CallbackFailed message={message} />}

      {state === "unauthenticated" && <CallbackSignIn what="Linear" />}
    </div>
  );
}

export default function LinearCallbackPage(): React.ReactNode {
  return (
    <IntegrationCallbackPage title="Linear Integration" description="Connecting your Linear workspace">
      {() => <CallbackContent />}
    </IntegrationCallbackPage>
  );
}
