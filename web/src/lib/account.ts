import { functionErrorMessage } from "./billing";
import { supabase } from "./supabase";

/** Whether `typed` confirms deleting the account of `email`. */
export function confirmsAccountDeletion(typed: string, email: string): boolean {
  return email !== "" && typed.trim().toLowerCase() === email.toLowerCase();
}

/** delete-account wants a session that signed in within the last 10 minutes. */
export class SignInAgainRequired extends Error {}

/**
 * Asks delete-account to delete the signed-in account. It cancels the
 * subscription and destroys the Treq Cloud machines first. A refusal, such
 * as being the last owner of an organization, throws the server's sentence;
 * a session that signed in too long ago throws SignInAgainRequired.
 */
export async function deleteAccount(): Promise<void> {
  const { error } = await supabase.functions.invoke("delete-account", {
    body: {},
  });
  if (error) {
    const message = await functionErrorMessage(
      error,
      "Your account could not be deleted.",
    );
    const context = (error as { context?: unknown }).context;
    const body =
      context instanceof Response
        ? ((await context.clone().json().catch(() => null)) as {
            code?: unknown;
          } | null)
        : null;
    throw body?.code === "reauthentication_required"
      ? new SignInAgainRequired(message)
      : new Error(message);
  }
}
