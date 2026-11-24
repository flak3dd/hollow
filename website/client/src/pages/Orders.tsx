import { Link } from "wouter";
import { ArrowLeft, ArrowUpRight } from "lucide-react";
import { ORDERS_PAGE } from "@shared/seo";
import { useAuth } from "@/_core/hooks/useAuth";
import { startLogin } from "@/const";
import { trpc } from "@/lib/trpc";
import { usePageMeta } from "@/usePageMeta";

function formatAmount(amount: number, currency: string) {
  const formatter = new Intl.NumberFormat(undefined, {
    style: "currency",
    currency: currency.toUpperCase(),
  });
  return formatter.format(
    amount / 10 ** (formatter.resolvedOptions().maximumFractionDigits ?? 2)
  );
}

export default function Orders() {
  usePageMeta(ORDERS_PAGE);
  const { user, loading } = useAuth();
  const history = trpc.purchase.history.useQuery(undefined, {
    enabled: !!user,
    retry: false,
  });
  const checkout =
    typeof window === "undefined"
      ? null
      : new URLSearchParams(window.location.search).get("checkout");
  const authConfigured =
    typeof window !== "undefined" &&
    Boolean(
      window.__MANUS_CONFIG__?.oauthPortalUrl &&
        window.__MANUS_CONFIG__?.projectId
    );

  return (
    <div className="orders-page">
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
      <main className="orders-main">
        <span className="eyebrow">
          <span className="eyebrow-dot" /> YOUR ACCOUNT
        </span>
        <h1>
          Purchase history<span className="brand-dot">.</span>
        </h1>
        <p className="orders-lead">
          Your confirmed purchases will appear here. A checkout return is not
          payment confirmation.
        </p>
        {checkout === "processing" && (
          <p className="orders-lead">
            Checkout has returned. A purchase appears only after payment is
            independently confirmed.
          </p>
        )}
        {checkout === "cancelled" && (
          <p className="orders-lead">
            Checkout was cancelled. No purchase has been confirmed by this
            return.
          </p>
        )}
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
                <h2>Account sign-in not yet active</h2>
                <p>
                  Paid subscriptions and account sign-in are not enabled on this
                  deployment yet. You can download Hollow directly from the home
                  page.
                </p>
                <Link href="/" className="button primary">
                  <ArrowLeft size={16} /> Back to downloads
                </Link>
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
                      confirmed at checkout · Fulfilment pending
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
                Hollow is not available for purchase yet. Confirmed orders will
                be shown here when the product becomes available.
              </p>
            </>
          )}
        </div>
      </main>
    </div>
  );
}
