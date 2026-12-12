import type React from "react";
import Layout from "@theme/Layout";
import BrowserOnly from "@docusaurus/BrowserOnly";
import useDocusaurusContext from "@docusaurus/useDocusaurusContext";
import { spinnerStyle } from "../lib/pageStyles";
import { signInHrefFor } from "../lib/utils";

// Shared by the GitHub App and Linear OAuth callback pages.
export const callbackStyles = {
  container: {
    display: "flex",
    flexDirection: "column",
    alignItems: "center",
    justifyContent: "center",
    minHeight: "60vh",
    gap: "1rem",
  },
  spinner: spinnerStyle,
  icon: {
    fontSize: "3rem",
    color: "var(--treq-ok)",
    fontWeight: 500,
  },
  text: {
    fontSize: "1rem",
    textAlign: "center",
    maxWidth: "480px",
  },
  link: {
    color: "var(--treq-link)",
    textDecoration: "underline",
    cursor: "pointer",
  },
} satisfies Record<string, React.CSSProperties>;

const styles = callbackStyles;

export function CallbackLoading({ text }: { text: string }) {
  return (
    <>
      <div style={styles.spinner} />
      <p style={styles.text}>{text}</p>
    </>
  );
}

export function CallbackFailed({ message }: { message: string }) {
  return (
    <>
      <div style={{ ...styles.icon, color: "var(--treq-danger)" }}>✕</div>
      <p style={{ ...styles.text, color: "var(--treq-danger)" }}>
        Connection failed: {message}
      </p>
      <a href="/dashboard?tab=integrations" style={styles.link}>
        Return to dashboard
      </a>
    </>
  );
}

export function CallbackSignIn({ what }: { what: string }) {
  return (
    <>
      <p style={styles.text}>You need to be signed in to link {what}.</p>
      <a
        href={signInHrefFor(window.location.pathname + window.location.search)}
        style={styles.link}
      >
        Sign in
      </a>
    </>
  );
}

// Integrations are a Pro feature: without the flag the page sends visitors home.
export function IntegrationCallbackPage({
  title,
  description,
  children,
}: {
  title: string;
  description: string;
  children: () => React.ReactNode;
}): React.ReactNode {
  const { siteConfig } = useDocusaurusContext();
  const flags = siteConfig.customFields?.featureFlags as { pro?: boolean } | undefined;

  if (!flags?.pro) {
    return (
      <BrowserOnly>
        {() => {
          window.location.href = "/";
          return null;
        }}
      </BrowserOnly>
    );
  }

  return (
    <Layout title={title} description={description}>
      <BrowserOnly>{children}</BrowserOnly>
    </Layout>
  );
}
