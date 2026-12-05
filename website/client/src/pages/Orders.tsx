import { useEffect, useMemo, useState } from "react";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { httpBatchLink, TRPCClientError } from "@trpc/client";
import superjson from "superjson";
import { Link } from "wouter";
import {
  ArrowLeft,
  ArrowUpRight,
  Check,
  Copy,
  CreditCard,
  Download,
  KeyRound,
  Loader2,
} from "lucide-react";
import { COOKIE_NAME, UNAUTHED_ERR_MSG } from "@shared/const";
import { ORDERS_PAGE } from "@shared/seo";
import { useAuth } from "@/_core/hooks/useAuth";
import { startLogin } from "@/const";
import { trpc } from "@/lib/trpc";
import { BillingPortalLookup } from "@/components/BillingPortalLookup";
import { firePurchaseOnce } from "@/lib/conversion-events";
import { usePageMeta } from "@/usePageMeta";

interface CheckoutStatusResponse {
  state: "pending" | "confirmed";
  productKey?: string;
  subscriptionStatus?: string;
  customerEmailMasked?: string;
  amountTotal?: number | null;
  taxAmount?: number | null;
  currency?: string;
  currentPeriodEnd?: number | null;
  cancelAtPeriodEnd?: boolean;
  keyPrefix?: string | null;
  keyStatus?: string | null;
  accessKey?: string | null;
  accessKeyReveal?:
    | "email_required"
    | "email_mismatch"
    | "available"
    | "expired"
    | "unavailable";
  analyticsEventId?: string | null;
  revealExpired?: boolean;
  revealExpiresAt?: number | null;
  emailSent?: boolean;
  emailConfigured?: boolean;
  portalAvailable?: boolean;
  ga4MeasurementId?: string | null;
  error?: string;
}

const CHECKOUT_SESSION_RE = /^cs_(live|test)_[A-Za-z0-9]+$/;

function readStashedCheckout(): {
  sessionId: string;
  checkout: string | null;
} {
  const params = new URLSearchParams(window.location.search);
  let sessionId = params.get("session_id")?.trim() ?? "";
  let checkout = params.get("checkout");
  try {
    if (!sessionId) {
      sessionId =
        sessionStorage.getItem("hollow-checkout-session")?.trim() ?? "";
    }
    if (!checkout) {
      checkout = sessionStorage.getItem("hollow-checkout-state");
    }
  } catch {
    // Private mode can block sessionStorage. The URL still works.
  }
  if (!CHECKOUT_SESSION_RE.test(sessionId)) sessionId = "";
  return { sessionId, checkout };
}

function formatAmount(amount: number, currency: string) {
  const formatter = new Intl.NumberFormat(undefined, {
    style: "currency",
    currency: currency.toUpperCase(),
  });
  return formatter.format(
    amount / 10 ** (formatter.resolvedOptions().maximumFractionDigits ?? 2)
  );
}

function formatUnixDate(unixSeconds: number | null | undefined): string | null {
  if (!unixSeconds || !Number.isFinite(unixSeconds)) return null;
  return new Date(unixSeconds * 1000).toLocaleDateString(undefined, {
    year: "numeric",
    month: "short",
    day: "numeric",
  });
}

function statusLabel(status: string | undefined): string {
  switch (status) {
    case "active":
      return "Active";
    case "trialing":
      return "Trialing";
    case "past_due":
      return "Past due";
    case "canceled":
      return "Canceled";
    case "unpaid":
      return "Unpaid";
    default:
      return status ? status.replaceAll("_", " ") : "Confirmed";
  }
}

function createOrdersQueryClient() {
  const queryClient = new QueryClient({
    defaultOptions: {
      queries: {
        retry: false,
        enabled: typeof window !== "undefined",
        refetchOnWindowFocus: false,
      },
    },
  });
  const redirectIfUnauthed = (error: unknown) => {
    if (!(error instanceof TRPCClientError) || typeof window === "undefined") {
      return;
    }
    if (error.message === UNAUTHED_ERR_MSG) {
      startLogin();
    }
  };
  queryClient.getQueryCache().subscribe(event => {
    if (event.type === "updated" && event.action.type === "error") {
      redirectIfUnauthed(event.query.state.error);
    }
  });
  queryClient.getMutationCache().subscribe(event => {
    if (event.type === "updated" && event.action.type === "error") {
      redirectIfUnauthed(event.mutation.state.error);
    }
  });
  return queryClient;
}

function createOrdersTrpcClient() {
  return trpc.createClient({
    links: [
      httpBatchLink({
        url:
          typeof window === "undefined"
            ? "https://hollowbrowser.com/api/trpc"
            : "/api/trpc",
        transformer: superjson,
        headers() {
          try {
            const raw = sessionStorage.getItem("manus-cookie");
            if (raw) {
              const prefix = `${COOKIE_NAME}=`;
              const pair = raw
                .split(";")
                .find(s => s.trim().startsWith(prefix));
              const token = pair?.trim().slice(prefix.length);
              if (token) return { Authorization: `Bearer ${token}` };
            }
          } catch {
            // sessionStorage unavailable
          }
          return {};
        },
        fetch(input, init) {
          return globalThis.fetch(input, {
            ...(init ?? {}),
            credentials: "include",
          });
        },
      }),
    ],
  });
}

export default function Orders() {
  const queryClient = useMemo(createOrdersQueryClient, []);
  const trpcClient = useMemo(createOrdersTrpcClient, []);
  return (
    <trpc.Provider client={trpcClient} queryClient={queryClient}>
      <QueryClientProvider client={queryClient}>
        <OrdersContent />
      </QueryClientProvider>
    </trpc.Provider>
  );
}

function OrdersContent() {
  usePageMeta(ORDERS_PAGE);
  const { user, loading } = useAuth();
  const history = trpc.purchase.history.useQuery(undefined, {
    enabled: !!user,
    retry: false,
  });

  const stashed =
    typeof window === "undefined"
      ? { sessionId: "", checkout: null as string | null }
      : readStashedCheckout();
  const checkout = stashed.checkout;
  const sessionId = stashed.sessionId;
  const hasSessionId = /^cs_(live|test)_[A-Za-z0-9]+$/.test(sessionId);

  const authConfigured =
    typeof window !== "undefined" &&
    Boolean(
      window.__MANUS_CONFIG__?.oauthPortalUrl &&
        window.__MANUS_CONFIG__?.projectId
    );

  const [sessionStatus, setSessionStatus] =
    useState<CheckoutStatusResponse | null>(null);
  const [statusLoading, setStatusLoading] = useState(hasSessionId);
  const [statusError, setStatusError] = useState<string | null>(null);
  const [copiedKey, setCopiedKey] = useState(false);
  const [portalBusy, setPortalBusy] = useState(false);
  const [portalError, setPortalError] = useState<string | null>(null);
  const [resendBusy, setResendBusy] = useState(false);
  const [resendNote, setResendNote] = useState<string | null>(null);
  const [checkoutBusy, setCheckoutBusy] = useState(false);
  const [checkoutError, setCheckoutError] = useState<string | null>(null);
  const [revealEmail, setRevealEmail] = useState("");
  const [confirmedEmail, setConfirmedEmail] = useState("");

  useEffect(() => {
    if (!hasSessionId) return;
    let cancelled = false;
    let attempts = 0;
    let timer: ReturnType<typeof setTimeout> | null = null;

    async function pollStatus() {
      attempts += 1;
      try {
        const query = new URLSearchParams({ session_id: sessionId });
        if (confirmedEmail) query.set("email", confirmedEmail);
        const res = await fetch(
          `/api/billing/checkout-status?${query.toString()}`,
          { cache: "no-store" }
        );
        const data = (await res
          .json()
          .catch(() => ({}))) as CheckoutStatusResponse;
        if (cancelled) return;
        if (!res.ok) {
          setStatusError(
            data.error || "Could not verify checkout confirmation right now."
          );
          setStatusLoading(false);
          return;
        }
        setSessionStatus(data);
        if (data.state === "confirmed") {
          setStatusLoading(false);
          return;
        }
        if (attempts < 8) {
          timer = setTimeout(pollStatus, 2000);
        } else {
          setStatusLoading(false);
        }
      } catch {
        if (!cancelled) {
          setStatusError(
            "Unable to contact the billing server. Refresh this page to check again."
          );
          setStatusLoading(false);
        }
      }
    }

    pollStatus();
    return () => {
      cancelled = true;
      if (timer) clearTimeout(timer);
    };
  }, [hasSessionId, sessionId, confirmedEmail]);

  useEffect(() => {
    if (!hasSessionId || sessionStatus?.state !== "confirmed") return;
    if (!sessionStatus.analyticsEventId) return;
    firePurchaseOnce({
      eventId: sessionStatus.analyticsEventId,
      amountTotalCents: sessionStatus.amountTotal,
      currency: sessionStatus.currency,
      ga4MeasurementId: sessionStatus.ga4MeasurementId,
    });
  }, [
    hasSessionId,
    sessionStatus?.state,
    sessionStatus?.analyticsEventId,
    sessionStatus?.amountTotal,
    sessionStatus?.currency,
    sessionStatus?.ga4MeasurementId,
  ]);

  async function copyAccessKey(key: string) {
    try {
      await navigator.clipboard.writeText(key);
      setCopiedKey(true);
      setTimeout(() => setCopiedKey(false), 2500);
    } catch {
      // Clipboard API unavailable; user can still select the code block.
    }
  }

  function downloadAccessKeyFile(key: string) {
    const content = [
      "Hollow Browser — Subscription Access Key",
      "========================================",
      `Access Key: ${key}`,
      `Download:   https://hollowbrowser.com/downloads/Hollow-macOS.dmg`,
      "",
      "How to activate Hollow on macOS:",
      "1. Open Hollow-macOS.dmg and drag Hollow.app to Applications.",
      "2. Control-click Hollow.app and choose Open.",
      "3. Sign in with the billing email you used at Stripe Checkout and the Access Key above.",
      "",
      "Keep this key private. Hollow stores only a one-way cryptographic hash.",
      "",
    ].join("\n");
    const blob = new Blob([content], { type: "text/plain;charset=utf-8" });
    const url = URL.createObjectURL(blob);
    const a = document.createElement("a");
    a.href = url;
    a.download = "hollow-access-key.txt";
    document.body.appendChild(a);
    a.click();
    a.remove();
    URL.revokeObjectURL(url);
  }

  async function resendKeyEmail() {
    if (!hasSessionId || resendBusy) return;
    setResendBusy(true);
    setResendNote(null);
    try {
      const res = await fetch("/api/billing/resend-email", {
        method: "POST",
        headers: { "Content-Type": "application/json" },
        body: JSON.stringify({ sessionId, email: confirmedEmail }),
      });
      const data = (await res.json().catch(() => ({}))) as {
        sent?: boolean;
        customerEmailMasked?: string;
        error?: string;
      };
      if (!res.ok || !data.sent) {
        setResendNote(data.error || "Could not resend email right now.");
        return;
      }
      setResendNote(
        `Access Key emailed to ${data.customerEmailMasked || "your billing email"}.`
      );
    } catch {
      setResendNote("Could not reach the email server right now.");
    } finally {
      setResendBusy(false);
    }
  }

  async function openBillingPortal() {
    if (!hasSessionId || portalBusy) return;
    setPortalBusy(true);
    setPortalError(null);
    try {
      const res = await fetch("/api/billing/portal", {
        method: "POST",
        headers: { "Content-Type": "application/json" },
        body: JSON.stringify({ sessionId, email: confirmedEmail }),
      });
      const data = (await res.json().catch(() => ({}))) as {
        url?: string;
        error?: string;
      };
      if (!res.ok || !data.url) {
        setPortalError(
          data.error || "Could not open the Stripe Billing Portal right now."
        );
        return;
      }
      window.location.assign(data.url);
    } catch {
      setPortalError("Could not reach the Stripe Billing Portal right now.");
    } finally {
      setPortalBusy(false);
    }
  }

  async function startCheckout() {
    if (checkoutBusy) return;
    setCheckoutBusy(true);
    setCheckoutError(null);
    try {
      const res = await fetch("/api/billing/checkout", {
        method: "POST",
        headers: { "Content-Type": "application/json" },
        body: JSON.stringify({}),
      });
      const data = (await res.json().catch(() => ({}))) as {
        url?: string;
        error?: string;
      };
      if (!res.ok || !data.url) {
        setCheckoutError(
          data.error || "Checkout is temporarily unavailable right now."
        );
        return;
      }
      window.location.assign(data.url);
    } catch {
      setCheckoutError("Could not start Stripe Checkout right now.");
    } finally {
      setCheckoutBusy(false);
    }
  }

  const renewalDate = formatUnixDate(sessionStatus?.currentPeriodEnd);

  return (
    <div className="orders-page">
      <a className="skip-link" href="#main">
        Skip to content
      </a>
      <header className="header">
        <div className="header-inner">
          <Link href="/" className="brand">
            <img
              src="/manus-storage/hollow-icon-128.webp"
              alt=""
              width={34}
              height={34}
            />
            <span>
              hollow<span className="brand-dot">.</span>
            </span>
          </Link>
          <Link href="/" className="header-cta">
            <ArrowLeft size={15} /> Back to Hollow
          </Link>
        </div>
      </header>
      <main id="main" className="orders-main">
        <span className="eyebrow">
          <span className="eyebrow-dot" /> SUBSCRIPTION &amp; ACCESS
        </span>
        <h1>
          Purchase history<span className="brand-dot">.</span>
        </h1>
        <p className="orders-lead">
          Once Stripe confirms your payment, your Access Key and order details
          show up here.
        </p>

        {checkout === "cancelled" && (
          <div className="orders-card orders-notice">
            <h2>Checkout cancelled</h2>
            <p>
              No payment was processed and no subscription was created. You can
              start a US$9.99 / month subscription anytime below.
            </p>
            <div className="orders-actions">
              <button
                type="button"
                className="button primary"
                onClick={startCheckout}
                disabled={checkoutBusy}
              >
                {checkoutBusy
                  ? "Opening Stripe Checkout…"
                  : "Subscribe — US$9.99 / mo"}{" "}
                <ArrowUpRight size={16} />
              </button>
              <a
                href="/downloads/Hollow-macOS.dmg"
                download="Hollow-macOS.dmg"
                className="button secondary"
              >
                <Download size={16} /> Download for macOS
              </a>
            </div>
            {checkoutError ? (
              <p className="orders-error" role="alert">
                {checkoutError}
              </p>
            ) : null}
          </div>
        )}

        {hasSessionId ? (
          <div className="orders-card">
            {statusLoading ? (
              <div className="orders-loading">
                <Loader2 size={18} className="orders-spinner" />
                <p>
                  Verifying payment with Stripe and preparing your Access Key…
                </p>
              </div>
            ) : statusError ? (
              <>
                <h2>Verification error</h2>
                <p className="orders-error" role="alert">
                  {statusError}
                </p>
              </>
            ) : sessionStatus?.state === "confirmed" ? (
              <>
                <div className="orders-header-row">
                  <div>
                    <span className="orders-badge">
                      <Check size={14} />{" "}
                      {statusLabel(sessionStatus.subscriptionStatus)}
                    </span>
                    <h2>Hollow Browser for macOS</h2>
                  </div>
                  {sessionStatus.amountTotal != null &&
                  sessionStatus.currency ? (
                    <strong className="orders-price">
                      {formatAmount(
                        sessionStatus.amountTotal,
                        sessionStatus.currency
                      )}
                      <span> / mo</span>
                    </strong>
                  ) : null}
                </div>

                <div className="orders-summary-grid">
                  {sessionStatus.customerEmailMasked ? (
                    <div>
                      <span>Billing email</span>
                      <strong>{sessionStatus.customerEmailMasked}</strong>
                    </div>
                  ) : null}
                  {sessionStatus.taxAmount != null &&
                  sessionStatus.taxAmount > 0 &&
                  sessionStatus.currency ? (
                    <div>
                      <span>Tax included</span>
                      <strong>
                        {formatAmount(
                          sessionStatus.taxAmount,
                          sessionStatus.currency
                        )}
                      </strong>
                    </div>
                  ) : null}
                  {renewalDate ? (
                    <div>
                      <span>
                        {sessionStatus.cancelAtPeriodEnd
                          ? "Access ends"
                          : "Next renewal"}
                      </span>
                      <strong>{renewalDate}</strong>
                    </div>
                  ) : null}
                </div>

                <div className="access-key-box">
                  <div className="access-key-header">
                    <span>
                      <KeyRound size={15} /> Hollow Access Key
                    </span>
                    {sessionStatus.keyPrefix ? (
                      <code>{sessionStatus.keyPrefix}…</code>
                    ) : null}
                  </div>
                  {sessionStatus.accessKey ? (
                    <>
                      <div className="access-key-row">
                        <code className="access-key-value">
                          {sessionStatus.accessKey}
                        </code>
                        <div
                          className="orders-actions"
                          style={{ marginTop: 0 }}
                        >
                          <button
                            type="button"
                            className="button secondary access-key-copy"
                            onClick={() =>
                              copyAccessKey(sessionStatus.accessKey!)
                            }
                          >
                            {copiedKey ? (
                              <>
                                <Check size={15} /> Copied
                              </>
                            ) : (
                              <>
                                <Copy size={15} /> Copy key
                              </>
                            )}
                          </button>
                          <button
                            type="button"
                            className="button secondary access-key-copy"
                            onClick={() =>
                              downloadAccessKeyFile(sessionStatus.accessKey!)
                            }
                          >
                            <Download size={15} /> Save .txt
                          </button>
                          {sessionStatus.emailConfigured ? (
                            <button
                              type="button"
                              className="button secondary access-key-copy"
                              onClick={resendKeyEmail}
                              disabled={resendBusy}
                            >
                              {resendBusy ? "Sending…" : "Resend email"}
                            </button>
                          ) : null}
                        </div>
                      </div>
                      {resendNote ? (
                        <p className="orders-small" style={{ marginTop: 10 }}>
                          {resendNote}
                        </p>
                      ) : sessionStatus.emailSent ? (
                        <p className="orders-small" style={{ marginTop: 10 }}>
                          A copy of this Access Key was automatically emailed to{" "}
                          <strong>{sessionStatus.customerEmailMasked}</strong>.
                        </p>
                      ) : null}
                      <p className="access-key-warning">
                        Open <strong>Hollow.app</strong> after installing and
                        sign in with your Stripe billing email and this Access
                        Key. Save a copy now—for security, we only show the full
                        key on this page for 30 minutes after checkout, and our
                        server only keeps a one-way hash.
                      </p>
                    </>
                  ) : sessionStatus.accessKeyReveal === "email_required" ||
                    sessionStatus.accessKeyReveal === "email_mismatch" ? (
                    <form
                      onSubmit={event => {
                        event.preventDefault();
                        setConfirmedEmail(revealEmail.trim().toLowerCase());
                      }}
                    >
                      <p className="orders-small">
                        Enter the billing email from checkout to show your
                        Access Key. The checkout link alone is not enough.
                      </p>
                      <label className="orders-field" htmlFor="reveal-email">
                        Billing email
                        <input
                          id="reveal-email"
                          name="email"
                          type="email"
                          autoComplete="email"
                          value={revealEmail}
                          onChange={event => setRevealEmail(event.target.value)}
                          required
                        />
                      </label>
                      <button type="submit" className="button secondary">
                        Show Access Key
                      </button>
                      {sessionStatus.accessKeyReveal === "email_mismatch" ? (
                        <p className="orders-error" role="alert">
                          That email does not match this order.
                        </p>
                      ) : null}
                    </form>
                  ) : sessionStatus.keyStatus === "revoked" ? (
                    <p className="orders-error">
                      This Access Key has been revoked because the subscription
                      is no longer active.
                    </p>
                  ) : (
                    <p className="orders-small">
                      The 30-minute key reveal window for this checkout session
                      has closed. If you misplaced your key, email{" "}
                      <a href="mailto:support@hollowbrowser.com">
                        support@hollowbrowser.com
                      </a>{" "}
                      from your billing email with your key prefix.
                    </p>
                  )}
                </div>

                <div className="orders-actions">
                  <a
                    href="/downloads/Hollow-macOS.dmg"
                    download="Hollow-macOS.dmg"
                    className="button primary"
                  >
                    <Download size={16} /> Download Hollow for macOS
                  </a>
                  {sessionStatus.portalAvailable ? (
                    <button
                      type="button"
                      className="button secondary"
                      onClick={openBillingPortal}
                      disabled={
                        portalBusy ||
                        sessionStatus.accessKeyReveal !== "available"
                      }
                    >
                      <CreditCard size={16} />{" "}
                      {portalBusy
                        ? "Opening Billing Portal…"
                        : "Manage subscription & invoices"}
                    </button>
                  ) : null}
                </div>
                {portalError ? (
                  <p className="orders-error" role="alert">
                    {portalError}
                  </p>
                ) : null}
              </>
            ) : (
              <>
                <h2>Payment verification pending</h2>
                <p>
                  Stripe has not confirmed this checkout session yet. If you
                  just completed payment, refresh this page in a few seconds.
                </p>
                <button
                  type="button"
                  className="button secondary"
                  onClick={() => window.location.reload()}
                >
                  Check status again
                </button>
              </>
            )}
          </div>
        ) : checkout === "cancelled" ? null : (
          <div className="orders-card">
            {loading ? (
              <p>Checking your account…</p>
            ) : !user ? (
              authConfigured ? (
                <>
                  <h2>Sign in to view purchases</h2>
                  <p>Purchase history is private to your account.</p>
                  <button
                    type="button"
                    className="button primary"
                    onClick={() => startLogin()}
                  >
                    Sign in <ArrowUpRight size={16} />
                  </button>
                </>
              ) : (
                <>
                  <h2>Subscribe or check your confirmation link</h2>
                  <p>
                    Account sign-in is not enabled on this site yet. When you
                    subscribe through Stripe Checkout, Stripe sends you right
                    back here with your Access Key and Billing Portal link, and
                    emails you a copy as well.
                  </p>
                  <div className="orders-actions">
                    <button
                      type="button"
                      className="button primary"
                      onClick={startCheckout}
                      disabled={checkoutBusy}
                    >
                      {checkoutBusy
                        ? "Opening Stripe Checkout…"
                        : "Subscribe — US$9.99 / mo"}{" "}
                      <ArrowUpRight size={16} />
                    </button>
                    <a
                      href="/downloads/Hollow-macOS.dmg"
                      download="Hollow-macOS.dmg"
                      className="button secondary"
                    >
                      <Download size={16} /> Download for macOS
                    </a>
                  </div>
                  {checkoutError ? (
                    <p className="orders-error" role="alert">
                      {checkoutError}
                    </p>
                  ) : null}
                </>
              )
            ) : history.isLoading ? (
              <p>Loading purchase history…</p>
            ) : history.isError ? (
              <p className="orders-error">
                Purchase history is temporarily unavailable. Please try again
                later.
              </p>
            ) : history.data?.length ? (
              <ul className="orders-list">
                {history.data.map(order => (
                  <li key={order.id}>
                    <div>
                      <strong>Hollow Workspace</strong>
                      <p className="orders-small">
                        {new Date(order.date).toLocaleDateString()} · Payment
                        confirmed at checkout
                      </p>
                    </div>
                    <strong>
                      {order.amount != null && order.currency
                        ? formatAmount(order.amount, order.currency)
                        : "Amount unavailable"}
                    </strong>
                  </li>
                ))}
              </ul>
            ) : (
              <>
                <h2>No confirmed purchases</h2>
                <p>
                  Your confirmed Hollow subscriptions will appear here after
                  Stripe Checkout completes.
                </p>
              </>
            )}
          </div>
        )}
        <BillingPortalLookup />
      </main>
    </div>
  );
}
