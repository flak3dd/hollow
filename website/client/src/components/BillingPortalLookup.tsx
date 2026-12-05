import { useId, useState, type FormEvent } from "react";

const EMAIL_PATTERN = /^[^\s@]+@[^\s@]+\.[^\s@]+$/;

export function BillingPortalLookup() {
  const id = useId();
  const [email, setEmail] = useState("");
  const [status, setStatus] = useState<
    | { kind: "idle" }
    | { kind: "sending" }
    | { kind: "done"; message: string }
    | { kind: "error"; message: string }
  >({ kind: "idle" });

  async function handleSubmit(event: FormEvent<HTMLFormElement>) {
    event.preventDefault();
    const trimmed = email.trim();
    if (!EMAIL_PATTERN.test(trimmed)) {
      setStatus({
        kind: "error",
        message: "Enter a valid email address.",
      });
      return;
    }
    setStatus({ kind: "sending" });
    try {
      const res = await fetch("/api/billing/portal-link", {
        method: "POST",
        headers: { "Content-Type": "application/json" },
        body: JSON.stringify({ email: trimmed }),
      });
      const data = (await res.json().catch(() => ({}))) as {
        message?: string;
        error?: string;
      };
      if (!res.ok) {
        setStatus({
          kind: "error",
          message: data.error || "Please try again in a moment.",
        });
        return;
      }
      setStatus({
        kind: "done",
        message:
          data.message ||
          "If that email has a Hollow subscription, a billing portal link is on its way.",
      });
    } catch {
      setStatus({
        kind: "error",
        message: "Could not reach the billing server. Please try again.",
      });
    }
  }

  return (
    <form className="orders-card orders-portal-lookup" onSubmit={handleSubmit}>
      <h2>Email me a billing portal link</h2>
      <p>
        Enter the email you used at checkout. If it matches a Hollow
        subscription, we email a Stripe Billing Portal link. The confirmation
        looks the same either way.
      </p>
      <label className="orders-field" htmlFor={`${id}-email`}>
        Purchase email
        <input
          id={`${id}-email`}
          name="email"
          type="email"
          autoComplete="email"
          value={email}
          onChange={event => setEmail(event.target.value)}
          required
        />
      </label>
      <button
        type="submit"
        className="button secondary"
        disabled={status.kind === "sending"}
      >
        {status.kind === "sending"
          ? "Sending…"
          : "Email me a billing portal link"}
      </button>
      <p
        className={status.kind === "error" ? "orders-error" : "orders-small"}
        role="status"
        aria-live="polite"
      >
        {status.kind === "error" || status.kind === "done"
          ? status.message
          : ""}
      </p>
    </form>
  );
}
