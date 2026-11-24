import { useId, useState, type FormEvent } from "react";

/**
 * Early-access sign-up form (name and email only).
 *
 * TODO(early-access backend): there is no endpoint that stores sign-ups yet.
 * Decide where they go (a Drizzle table plus a tRPC mutation in
 * `server/routers.ts`, or a mailing-list provider) and whether a confirmation
 * email is sent (`docs/marketing/templates/early_access.html`). Until then the
 * form is only rendered when `EARLY_ACCESS_FORM_ENABLED` is true, and
 * `onSubmit` must be supplied by the caller.
 */
export const EARLY_ACCESS_FORM_ENABLED = false;

export type EarlyAccessSignup = { name: string; email: string };

type Status =
  | { kind: "idle" }
  | { kind: "sending" }
  | { kind: "done" }
  | { kind: "error"; message: string };

const EMAIL_PATTERN = /^[^\s@]+@[^\s@]+\.[^\s@]+$/;

export function validateEarlyAccess(input: EarlyAccessSignup): string | null {
  if (!input.name.trim()) return "Please enter your name.";
  if (!EMAIL_PATTERN.test(input.email.trim()))
    return "Please enter a valid email address.";
  return null;
}

export function EarlyAccessForm({
  onSubmit,
}: {
  onSubmit: (signup: EarlyAccessSignup) => Promise<void>;
}) {
  const id = useId();
  const [name, setName] = useState("");
  const [email, setEmail] = useState("");
  const [status, setStatus] = useState<Status>({ kind: "idle" });

  async function handleSubmit(event: FormEvent<HTMLFormElement>) {
    event.preventDefault();
    const signup = { name: name.trim(), email: email.trim() };
    const problem = validateEarlyAccess(signup);
    if (problem) {
      setStatus({ kind: "error", message: problem });
      return;
    }
    setStatus({ kind: "sending" });
    try {
      await onSubmit(signup);
      setStatus({ kind: "done" });
    } catch {
      setStatus({
        kind: "error",
        message: "Something went wrong. Please try again in a moment.",
      });
    }
  }

  if (status.kind === "done") {
    return (
      <p className="early-access-done" role="status">
        Thanks, you’re on the list. We’ll email you when early access opens.
      </p>
    );
  }

  return (
    <form
      className="early-access-form"
      onSubmit={handleSubmit}
      noValidate
      aria-describedby={`${id}-status`}
    >
      <label htmlFor={`${id}-name`}>Name</label>
      <input
        id={`${id}-name`}
        name="name"
        autoComplete="name"
        value={name}
        onChange={e => setName(e.target.value)}
        required
      />
      <label htmlFor={`${id}-email`}>Email</label>
      <input
        id={`${id}-email`}
        name="email"
        type="email"
        autoComplete="email"
        value={email}
        onChange={e => setEmail(e.target.value)}
        required
      />
      <button
        type="submit"
        className="button primary"
        disabled={status.kind === "sending"}
      >
        {status.kind === "sending" ? "Joining…" : "Join early access"}
      </button>
      <p id={`${id}-status`} className="early-access-status" aria-live="polite">
        {status.kind === "error" ? status.message : ""}
      </p>
    </form>
  );
}
