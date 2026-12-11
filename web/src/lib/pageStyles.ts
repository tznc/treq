import type { CSSProperties } from "react";

// Inline styles shared by the sign-in, auth, integration callback and
// dashboard pages. Pages spread these and override what differs.

export const spinnerStyle: CSSProperties = {
  width: "32px",
  height: "32px",
  border: "3px solid var(--ifm-color-emphasis-200)",
  borderTopColor: "var(--ifm-color-primary)",
  borderRadius: "50%",
  animation: "spin 0.8s linear infinite",
};

export const authStyles = {
  container: {
    display: "flex",
    justifyContent: "center",
    alignItems: "center",
    minHeight: "60vh",
    padding: "2rem",
  },
  card: {
    width: "100%",
    maxWidth: "400px",
    padding: "2rem",
    borderRadius: "12px",
    border: "1px solid var(--ifm-color-emphasis-200)",
    backgroundColor: "var(--ifm-background-color)",
  },
  spinner: { ...spinnerStyle, margin: "0 auto 1rem" },
  title: {
    fontSize: "1.5rem",
    fontWeight: 500,
    marginBottom: "0.5rem",
  },
  subtitle: {
    fontSize: "0.9rem",
    color: "var(--ifm-color-emphasis-600)",
    marginBottom: "1.5rem",
  },
  text: {
    fontSize: "0.9rem",
    color: "var(--ifm-color-emphasis-600)",
    marginBottom: "0.5rem",
  },
  error: {
    padding: "0.75rem",
    borderRadius: "8px",
    backgroundColor: "rgba(239, 68, 68, 0.1)",
    color: "var(--treq-danger)",
    fontSize: "0.85rem",
    marginBottom: "1rem",
  },
  input: {
    width: "100%",
    padding: "0.75rem 1rem",
    borderRadius: "8px",
    border: "1px solid var(--ifm-color-emphasis-300)",
    backgroundColor: "var(--ifm-background-color)",
    color: "var(--ifm-font-color-base)",
    fontSize: "0.9rem",
    marginBottom: "0.75rem",
    boxSizing: "border-box",
  },
  submitButton: {
    width: "100%",
    padding: "0.75rem 1rem",
    borderRadius: "8px",
    border: "none",
    background: "var(--treq-brand)",
    color: "var(--treq-on-brand)",
    fontSize: "0.9rem",
    fontWeight: 500,
    cursor: "pointer",
    transition: "all 0.2s",
  },
  link: {
    display: "inline-block",
    marginTop: "1rem",
    color: "var(--treq-link)",
    fontWeight: 500,
  },
  primaryLink: {
    display: "inline-block",
    marginTop: "1rem",
    padding: "0.6rem 1.5rem",
    borderRadius: "8px",
    background: "var(--treq-brand)",
    color: "var(--treq-on-brand)",
    fontWeight: 500,
    textDecoration: "none",
  },
} satisfies Record<string, CSSProperties>;
