import { useId, useState, type FormEvent } from "react";

/**
 * Lead form for the availability card and the footer.
 * Posts to `POST /api/leads`. The honeypot field is `company`.
 */
export const EARLY_ACCESS_FORM_ENABLED = true;

export type EarlyAccessSignup = { name: string; email: string };
export type LeadSource = "availability" | "footer" | "mobile-download";

type Status =
  | { kind: "idle" }
  | { kind: "sending" }
  | { kind: "done"; message: string }
  | { kind: "error"; message: string };

const EMAIL_PATTERN = /^[^\s@]+@[^\s@]+\.[^\s@]+$/;

export function validateEarlyAccess(input: EarlyAccessSignup): string | null {
  if (!input.name.trim()) return "Please enter your name.";
  if (!EMAIL_PATTERN.test(input.email.trim()))
    return "Please enter a valid email address.";
  return null;
}

export interface LeadRequest {
  email: string;
  source: LeadSource;
  name?: string;
  platform?: string;
  company?: string;
}

export async function submitLead(input: LeadRequest): Promise<string> {
  const res = await fetch("/api/leads", {
    method: "POST",
    headers: { "Content-Type": "application/json" },
    body: JSON.stringify(input),
  });
  const data = (await res.json().catch(() => ({}))) as {
    message?: string;
    error?: string;
  };
  if (!res.ok) {
    throw new Error(data.error || "Something went wrong. Please try again.");
  }
  return (
    data.message ||
    (input.source === "mobile-download"
      ? "If that address can receive mail, the Mac download link is on its way."
      : "Thanks. You're on the list.")
  );
}

export function EarlyAccessForm({
  source,
  onSubmit,
}: {
  source: LeadSource;
  onSubmit?: (signup: EarlyAccessSignup) => Promise<void>;
}) {
  const id = useId();
  const [name, setName] = useState("");
  const [email, setEmail] = useState("");
  const [platform, setPlatform] = useState("");
  const [company, setCompany] = useState("");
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
      if (onSubmit) {
        await onSubmit(signup);
        setStatus({ kind: "done", message: "Thanks. You're on the list." });
      } else {
        const message = await submitLead({
          email: signup.email,
          name: signup.name,
          source,
          platform: platform || undefined,
          company,
        });
        setStatus({ kind: "done", message });
      }
    } catch (err) {
      setStatus({
        kind: "error",
        message:
          err instanceof Error && err.message
            ? err.message
            : "Something went wrong. Please try again in a moment.",
      });
    }
  }

  if (status.kind === "done") {
    return (
      <p className="early-access-done" role="status">
        {status.message}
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
      <label htmlFor={`${id}-platform`}>Platform interest</label>
      <select
        id={`${id}-platform`}
        name="platform"
        value={platform}
        onChange={e => setPlatform(e.target.value)}
      >
        <option value="">No preference</option>
        <option value="macos">macOS</option>
        <option value="windows">Windows</option>
        <option value="ios">iPhone or iPad</option>
      </select>
      <div className="lead-honeypot" aria-hidden="true">
        <label htmlFor={`${id}-company`}>Company</label>
        <input
          id={`${id}-company`}
          name="company"
          tabIndex={-1}
          autoComplete="off"
          value={company}
          onChange={e => setCompany(e.target.value)}
        />
      </div>
      <button
        type="submit"
        className="button primary"
        disabled={status.kind === "sending"}
      >
        {status.kind === "sending" ? "Sending…" : "Email me updates"}
      </button>
      <p id={`${id}-status`} className="early-access-status" aria-live="polite">
        {status.kind === "error" ? status.message : ""}
      </p>
    </form>
  );
}

/** Shown on narrow screens next to the Mac download button. */
export function MacDownloadEmailForm() {
  const id = useId();
  const [email, setEmail] = useState("");
  const [company, setCompany] = useState("");
  const [status, setStatus] = useState<Status>({ kind: "idle" });

  async function handleSubmit(event: FormEvent<HTMLFormElement>) {
    event.preventDefault();
    if (!EMAIL_PATTERN.test(email.trim())) {
      setStatus({
        kind: "error",
        message: "Please enter a valid email address.",
      });
      return;
    }
    setStatus({ kind: "sending" });
    try {
      const message = await submitLead({
        email: email.trim(),
        source: "mobile-download",
        platform: "macos",
        company,
      });
      setStatus({ kind: "done", message });
    } catch (err) {
      setStatus({
        kind: "error",
        message:
          err instanceof Error && err.message
            ? err.message
            : "Something went wrong. Please try again in a moment.",
      });
    }
  }

  if (status.kind === "done") {
    return (
      <p className="early-access-done mobile-download-cta" role="status">
        {status.message}
      </p>
    );
  }

  return (
    <form
      className="early-access-form mobile-download-cta"
      onSubmit={handleSubmit}
    >
      <label htmlFor={`${id}-email`}>Email me the Mac download link</label>
      <input
        id={`${id}-email`}
        name="email"
        type="email"
        autoComplete="email"
        placeholder="you@example.com"
        value={email}
        onChange={e => setEmail(e.target.value)}
        required
      />
      <div className="lead-honeypot" aria-hidden="true">
        <label htmlFor={`${id}-company`}>Company</label>
        <input
          id={`${id}-company`}
          name="company"
          tabIndex={-1}
          autoComplete="off"
          value={company}
          onChange={e => setCompany(e.target.value)}
        />
      </div>
      <button
        type="submit"
        className="button secondary"
        disabled={status.kind === "sending"}
      >
        {status.kind === "sending"
          ? "Sending…"
          : "Email me the Mac download link"}
      </button>
      <p className="early-access-status" aria-live="polite">
        {status.kind === "error" ? status.message : ""}
      </p>
    </form>
  );
}
