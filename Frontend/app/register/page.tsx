"use client";

import { useEffect, useRef, useState } from "react";
import Link from "next/link";
import Navbar from "../components/Navbar";
import {
  API_BASE_URL,
  isValidStellarPublicKey,
  normalizeRegistration,
  serverFieldErrors,
  classifyAuthError,
  describeAuthError,
  requestNonce,
  setToken,
  walletLogin,
  type NonceChallenge,
} from "../lib/auth";

const EMAIL = /^[^\s@]+@[^\s@]+\.[^\s@]{2,}$/;
const USERNAME = /^[A-Za-z0-9_]{3,32}$/;
const BASE64 = /^[A-Za-z0-9+/]+={0,2}$/;

type Fields = { username: string; email: string; publicKey: string };
type FieldKey = keyof Fields;
type Errors = Partial<Record<FieldKey, string>>;

/**
 * idle       – filling in details (or a previous check was discarded)
 * requesting – nonce request in flight
 * challenge  – nonce issued, waiting for the wallet signature
 * verifying  – signature submitted, waiting for the server
 * done       – signature verified, session stored
 */
type Phase = "idle" | "requesting" | "challenge" | "verifying" | "done";

const FIELD_ORDER: FieldKey[] = ["username", "email", "publicKey"];

/** Pure validation so every rule lives in one place. */
function validate(raw: Fields): Errors {
  const { username, email, publicKey } = normalizeRegistration(raw);
  const errors: Errors = {};
  if (!username.trim()) errors.username = "Username is required.";
  else if (!USERNAME.test(username.trim()))
    errors.username = "Use 3-32 letters, numbers or underscores.";

  if (!email.trim()) errors.email = "Email is required.";
  else if (!EMAIL.test(email.trim())) errors.email = "Enter a valid email address.";

  if (!publicKey.trim()) errors.publicKey = "Stellar public key is required.";
  else if (!isValidStellarPublicKey(publicKey))
    errors.publicKey =
      "Not a valid Stellar public key. Check for a mistyped or missing character.";
  return errors;
}

function validateSignature(signature: string): string | null {
  const value = signature.trim();
  if (!value) return "Paste the signature produced by your wallet.";
  if (!BASE64.test(value)) return "The signature should be base64 text from your wallet.";
  return null;
}

const FIELDS: {
  key: FieldKey;
  label: string;
  type: string;
  placeholder: string;
  autoComplete: string;
  hint?: string;
}[] = [
  {
    key: "username",
    label: "Username",
    type: "text",
    placeholder: "satoshi_01",
    autoComplete: "username",
    hint: "3-32 letters, numbers or underscores.",
  },
  {
    key: "email",
    label: "Email",
    type: "email",
    placeholder: "you@example.com",
    autoComplete: "email",
  },
  {
    key: "publicKey",
    label: "Stellar public key",
    type: "text",
    placeholder: "G...",
    autoComplete: "off",
    hint: "Your wallet address: starts with G, 56 characters.",
  },
];

export default function RegisterPage() {
  const [values, setValues] = useState<Fields>({
    username: "",
    email: "",
    publicKey: "",
  });
  const [errors, setErrors] = useState<Errors>({});
  const [touched, setTouched] = useState<Partial<Record<FieldKey, boolean>>>({});
  const [phase, setPhase] = useState<Phase>("idle");
  const [serverError, setServerError] = useState<string | null>(null);
  const [notice, setNotice] = useState<string | null>(null);
  const [challenge, setChallenge] = useState<NonceChallenge | null>(null);
  const [expired, setExpired] = useState(false);
  const [signature, setSignature] = useState("");
  const [signatureError, setSignatureError] = useState<string | null>(null);
  const [copied, setCopied] = useState(false);

  const inputRefs = useRef<Partial<Record<FieldKey, HTMLInputElement | null>>>({});
  const signatureRef = useRef<HTMLTextAreaElement | null>(null);
  const serverErrorRef = useRef<HTMLParagraphElement | null>(null);
  // Every request gets an id; a response is applied only if its id is still
  // current. Editing the form, starting a new request or unmounting bumps the
  // id (and aborts the fetch), so late responses are ignored.
  const requestIdRef = useRef(0);
  const abortRef = useRef<AbortController | null>(null);

  const pending = phase === "requesting" || phase === "verifying";

  /** Abort any in-flight request and invalidate its response. */
  const cancelPending = () => {
    requestIdRef.current += 1;
    abortRef.current?.abort();
    abortRef.current = null;
  };

  const startRequest = () => {
    cancelPending();
    const controller = new AbortController();
    abortRef.current = controller;
    return { id: requestIdRef.current, signal: controller.signal };
  };

  const isCurrent = (id: number) => id === requestIdRef.current;

  useEffect(
    () => () => {
      requestIdRef.current += 1;
      abortRef.current?.abort();
    },
    [],
  );

  // Mark the challenge expired when its deadline passes so the user is told
  // before submitting a signature the server would reject.
  useEffect(() => {
    if (!challenge) return;
    const ms = new Date(challenge.expiresAt).getTime() - Date.now();
    if (Number.isNaN(ms)) return;
    const timer = window.setTimeout(() => setExpired(true), Math.max(ms, 0));
    return () => window.clearTimeout(timer);
  }, [challenge]);

  const discardChallenge = () => {
    setChallenge(null);
    setExpired(false);
    setSignature("");
    setSignatureError(null);
    setCopied(false);
  };

  const update = (key: FieldKey, value: string) => {
    const next = { ...values, [key]: value };
    setValues(next);
    if (touched[key]) setErrors(validate(next));

    // A nonce is bound to the public key it was issued for. If the details
    // change while a request is pending, or the key changes after a check was
    // issued, the old request or check no longer matches the form.
    if (phase === "requesting" || phase === "verifying") {
      cancelPending();
      setPhase(challenge && key !== "publicKey" ? "challenge" : "idle");
      if (key === "publicKey") discardChallenge();
      setNotice("Details changed, so the pending request was cancelled.");
    } else if (key === "publicKey" && challenge) {
      discardChallenge();
      setPhase("idle");
      setNotice("Public key changed. Request a new wallet check for this key.");
    }
  };

  const blur = (key: FieldKey) => {
    setTouched((t) => ({ ...t, [key]: true }));
    setErrors(validate(values));
  };

  const onRequestNonce = async (event: React.FormEvent) => {
    event.preventDefault();
    if (pending) return;
    setServerError(null);
    setNotice(null);

    const found = validate(values);
    setErrors(found);
    setTouched({ username: true, email: true, publicKey: true });
    const firstInvalid = FIELD_ORDER.find((key) => found[key]);
    if (firstInvalid) {
      inputRefs.current[firstInvalid]?.focus();
      return;
    }

    discardChallenge();
    setPhase("requesting");
    const { id, signal } = startRequest();
    try {
      const res = await fetch(`${API_BASE_URL}/auth/nonce`, {
        method: "POST",
        headers: { "Content-Type": "application/json" },
        // The nonce endpoint accepts only publicKey and rejects extra fields.
        body: JSON.stringify({
          publicKey: normalizeRegistration(values).publicKey,
        }),
      });
      const body = (await res.json()) as {
        message?: string;
        details?: unknown;
        data?: { message?: string; nonce?: string };
      };
      if (!res.ok) {
        const fieldErrors = serverFieldErrors(body);
        if (Object.keys(fieldErrors).length > 0) {
          setErrors(fieldErrors);
          return;
        }
        throw new Error(body.message || `Request failed (${res.status})`);
      }
      setNonceMessage(body.data?.message ?? body.data?.nonce ?? "Nonce issued.");
      const issued = await requestNonce(values.publicKey.trim(), signal);
      if (!isCurrent(id)) return;
      setChallenge(issued);
      setPhase("challenge");
      // Move focus to the next step so keyboard and screen-reader users land
      // on it.
      window.setTimeout(() => signatureRef.current?.focus(), 0);
    } catch (err) {
      if (!isCurrent(id)) return;
      setServerError(describeAuthError(err));
      setPhase("idle");
      window.setTimeout(() => serverErrorRef.current?.focus(), 0);
    }
  };

  const onVerify = async (event: React.FormEvent) => {
    event.preventDefault();
    if (pending || !challenge) return;
    setServerError(null);
    setNotice(null);

    if (expired) {
      discardChallenge();
      setPhase("idle");
      setServerError(
        "This wallet check has expired. Request a new one and sign it again.",
      );
      window.setTimeout(() => serverErrorRef.current?.focus(), 0);
      return;
    }

    const sigError = validateSignature(signature);
    setSignatureError(sigError);
    if (sigError) {
      signatureRef.current?.focus();
      return;
    }

    setPhase("verifying");
    const { id, signal } = startRequest();
    try {
      const result = await walletLogin(
        {
          publicKey: values.publicKey.trim(),
          signature: signature.trim(),
          nonce: challenge.nonce,
        },
        signal,
      );
      if (!isCurrent(id)) return;
      setToken(result.accessToken);
      discardChallenge();
      setPhase("done");
    } catch (err) {
      if (!isCurrent(id)) return;
      const outcome = classifyAuthError(err);
      const message = describeAuthError(err);
      if (outcome === "signature") {
        // The nonce is still valid: keep it and let the user re-sign.
        setSignatureError(message);
        setPhase("challenge");
        signatureRef.current?.focus();
      } else if (outcome === "expired" || outcome === "used" || outcome === "invalid") {
        // The nonce can't be reused; drop it and ask for a fresh one.
        discardChallenge();
        setServerError(message);
        setPhase("idle");
        window.setTimeout(() => serverErrorRef.current?.focus(), 0);
      } else {
        setServerError(message);
        setPhase("challenge");
      }
    }
  };

  const copyMessage = async () => {
    if (!challenge) return;
    try {
      await navigator.clipboard.writeText(challenge.message);
      setCopied(true);
    } catch {
      setCopied(false);
    }
  };

  if (phase === "done") {
    return (
      <main className="min-h-screen bg-[#02030a] px-4 py-12 text-white sm:px-6 lg:px-8">
        <Navbar />
        <div className="mx-auto max-w-md">
          <h1 className="mb-6 text-2xl font-bold">You&apos;re signed in</h1>
          <div
            role="status"
            className="rounded-2xl border border-cyan-400/30 bg-cyan-400/10 px-6 py-6 text-sm text-cyan-100"
          >
            <p className="mb-4">Your wallet signature was verified and your account is ready.</p>
            <Link
              href="/profile"
              className="inline-block rounded-full bg-cyan-300 px-6 py-3 font-semibold text-black transition hover:bg-cyan-200"
            >
              Go to your profile
            </Link>
          </div>
        </div>
      </main>
    );
  }

  return (
    <main className="min-h-screen bg-[#02030a] px-4 py-12 text-white sm:px-6 lg:px-8">
      <Navbar />
      <div className="mx-auto max-w-md">
        <h1 className="mb-6 text-2xl font-bold">Create your account</h1>
        <form
          onSubmit={onRequestNonce}
          noValidate
          aria-busy={phase === "requesting"}
          aria-labelledby="register-step-1"
          className="rounded-2xl border border-white/10 bg-black/20 px-6 py-8"
        >
          <h2 id="register-step-1" className="sr-only">
            Step 1: your details
          </h2>
          {FIELDS.map(({ key, label, type, placeholder, autoComplete, hint }) => {
            const message = touched[key] ? errors[key] : undefined;
            const hintId = hint ? `${key}-hint` : undefined;
            const errorId = `${key}-error`;
            const describedBy = [hintId, message ? errorId : undefined]
              .filter(Boolean)
              .join(" ");
            const isKey = key === "publicKey";
            return (
              <div key={key} className="mb-5">
                <label htmlFor={key} className="text-sm font-medium">
                  {label}
                </label>
                <input
                  ref={(el) => {
                    inputRefs.current[key] = el;
                  }}
                  id={key}
                  name={key}
                  type={type}
                  value={values[key]}
                  placeholder={placeholder}
                  autoComplete={autoComplete}
                  autoCapitalize={isKey ? "characters" : "none"}
                  autoCorrect="off"
                  spellCheck={false}
                  inputMode={type === "email" ? "email" : "text"}
                  required
                  aria-required="true"
                  aria-invalid={message ? true : undefined}
                  aria-describedby={describedBy || undefined}
                  aria-errormessage={message ? errorId : undefined}
                  onChange={(e) => update(key, e.target.value)}
                  onBlur={() => blur(key)}
                  className={`mt-2 w-full rounded-2xl border bg-black/50 px-4 py-3 text-sm outline-none placeholder:text-white/30 focus:border-cyan-400/40 ${
                    isKey ? "font-mono" : ""
                  } ${message ? "border-red-500/60" : "border-white/10"}`}
                />
                {hint && (
                  <p id={hintId} className="mt-1 text-xs text-white/50">
                    {hint}
                  </p>
                )}
                {message && (
                  <p id={errorId} className="mt-1 text-xs text-red-300">
                    {message}
                  </p>
                )}
              </div>
            );
          })}

          {serverError && (
            <p
              ref={serverErrorRef}
              role="alert"
              tabIndex={-1}
              className="mb-4 text-sm text-red-300"
            >
              {serverError}
            </p>
          )}
          <p aria-live="polite" className="mb-4 text-sm text-white/70 empty:hidden">
            {notice}
          </p>

          <button
            type="submit"
            disabled={pending}
            aria-busy={phase === "requesting"}
            className={`w-full rounded-full px-6 py-3 text-sm font-semibold transition disabled:cursor-not-allowed disabled:opacity-60 ${
              challenge
                ? "border border-white/20 text-white hover:border-white/40"
                : "bg-cyan-300 text-black hover:bg-cyan-200"
            }`}
          >
            {phase === "requesting"
              ? "Requesting wallet check…"
              : challenge
                ? "Request a new wallet check"
                : "Register"}
          </button>
        </form>

        {challenge && (
          <form
            onSubmit={onVerify}
            noValidate
            aria-busy={phase === "verifying"}
            aria-labelledby="register-step-2"
            className="mt-6 rounded-2xl border border-cyan-400/20 bg-black/20 px-6 py-8"
          >
            <h2 id="register-step-2" className="mb-2 text-lg font-semibold">
              Step 2: sign with your wallet
            </h2>
            <p id="challenge-help" className="mb-3 text-sm text-white/70">
              Sign this exact message with the wallet for{" "}
              <span className="break-all font-mono text-xs text-cyan-200">
                {values.publicKey.trim()}
              </span>
              , then paste the base64 signature below.
            </p>

            <label htmlFor="challenge-message" className="text-sm font-medium">
              Message to sign
            </label>
            <div className="mt-2 flex gap-2">
              <textarea
                id="challenge-message"
                readOnly
                rows={3}
                value={challenge.message}
                className="w-full resize-none rounded-2xl border border-white/10 bg-black/50 px-4 py-3 font-mono text-xs text-white/90 outline-none"
              />
              <button
                type="button"
                onClick={copyMessage}
                className="self-start rounded-full border border-white/20 px-4 py-2 text-xs hover:border-white/40"
              >
                {copied ? "Copied" : "Copy"}
              </button>
            </div>
            <p
              id="challenge-expiry"
              role={expired ? "alert" : undefined}
              className={`mt-1 mb-5 text-xs ${expired ? "text-red-300" : "text-white/50"}`}
            >
              {expired
                ? "This wallet check has expired. Request a new one above."
                : `Expires at ${new Date(challenge.expiresAt).toLocaleTimeString()}.`}
            </p>

            <label htmlFor="signature" className="text-sm font-medium">
              Signature
            </label>
            <textarea
              ref={signatureRef}
              id="signature"
              name="signature"
              rows={3}
              value={signature}
              autoComplete="off"
              autoCapitalize="none"
              autoCorrect="off"
              spellCheck={false}
              required
              aria-required="true"
              aria-invalid={signatureError ? true : undefined}
              aria-describedby={`challenge-help challenge-expiry${
                signatureError ? " signature-error" : ""
              }`}
              aria-errormessage={signatureError ? "signature-error" : undefined}
              onChange={(e) => {
                setSignature(e.target.value);
                if (signatureError) setSignatureError(null);
              }}
              className={`mt-2 w-full rounded-2xl border bg-black/50 px-4 py-3 font-mono text-xs outline-none placeholder:text-white/30 focus:border-cyan-400/40 ${
                signatureError ? "border-red-500/60" : "border-white/10"
              }`}
              placeholder="Base64 signature"
            />
            {signatureError && (
              <p id="signature-error" role="alert" className="mt-1 text-xs text-red-300">
                {signatureError}
              </p>
            )}

            <button
              type="submit"
              disabled={pending || expired}
              aria-busy={phase === "verifying"}
              className="mt-5 w-full rounded-full bg-cyan-300 px-6 py-3 text-sm font-semibold text-black transition hover:bg-cyan-200 disabled:cursor-not-allowed disabled:opacity-60"
            >
              {phase === "verifying" ? "Verifying…" : "Verify signature"}
            </button>
          </form>
        )}
      </div>
    </main>
  );
}
