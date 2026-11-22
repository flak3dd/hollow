import { Link } from "wouter";
import { ArrowLeft, ArrowUpRight } from "lucide-react";
import { useAuth } from "@/_core/hooks/useAuth";
import { startLogin } from "@/const";
import { trpc } from "@/lib/trpc";

function formatAmount(amount: number, currency: string) {
  const formatter = new Intl.NumberFormat(undefined, { style: "currency", currency: currency.toUpperCase() });
  return formatter.format(amount / 10 ** (formatter.resolvedOptions().maximumFractionDigits ?? 2));
}

export default function Orders() {
  const { user, loading } = useAuth();
  const history = trpc.purchase.history.useQuery(undefined, { enabled: !!user, retry: false });
  const checkout = new URLSearchParams(window.location.search).get("checkout");
  return <div className="orders-page"><header className="header"><div className="header-inner"><Link href="/" className="brand"><img src="/manus-storage/hollow-icon-master_e4d60f04.png" alt=""/><span>hollow<span className="brand-dot">.</span></span></Link><Link href="/" className="header-cta"><ArrowLeft size={15}/> Back to Hollow</Link></div></header><main className="orders-main"><span className="eyebrow"><span className="eyebrow-dot"/> YOUR ACCOUNT</span><h1>Purchase history<span className="brand-dot">.</span></h1><p>Your confirmed purchases will appear here. A checkout return is not payment confirmation.</p>{checkout === "processing" && <p>Checkout has returned. A purchase appears only after payment is independently confirmed.</p>}{checkout === "cancelled" && <p>Checkout was cancelled. No purchase has been confirmed by this return.</p>}<div className="orders-card">{loading ? <p>Checking your account…</p> : !user ? <><h2>Sign in to view purchases</h2><p>Purchase history is private to your account.</p><button className="button primary" onClick={() => startLogin()}>Sign in <ArrowUpRight size={16}/></button></> : history.isLoading ? <p>Loading purchase history…</p> : history.isError ? <p className="orders-error">Purchase history is temporarily unavailable. Please try again later.</p> : history.data?.length ? <ul className="orders-list">{history.data.map(order => <li key={order.id}><div><strong>Hollow for macOS</strong><p className="orders-small">{new Date(order.date).toLocaleDateString()} · Payment confirmed at checkout · Fulfilment pending</p></div><strong>{order.amount != null && order.currency ? formatAmount(order.amount, order.currency) : "Amount unavailable"}</strong></li>)}</ul> : <><h2>No confirmed purchases</h2><p>Hollow is not available for purchase yet. Confirmed orders will be shown here when the product becomes available.</p></>}</div></main></div>;
}
