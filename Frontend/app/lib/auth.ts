export const API_BASE_URL =
  process.env.NEXT_PUBLIC_API_BASE_URL ?? "http://localhost:3000";

const TOKEN_KEY = "quoin_access_token";

/** Access token persisted in localStorage so it survives reloads. */
export function getToken(): string | null {
  if (typeof window === "undefined") return null;
  return localStorage.getItem(TOKEN_KEY);
}

export function setToken(token: string): void {
  if (typeof window === "undefined") return;
  localStorage.setItem(TOKEN_KEY, token);
}

export function removeToken(): void {
  if (typeof window === "undefined") return;
  localStorage.removeItem(TOKEN_KEY);
}

export interface Wallet {
  id: string;
  publicKey: string;
  isPrimary: boolean;
  lastUsed: string | null;
}

export interface User {
  id: string;
  email: string | null;
  username: string | null;
  isActive: boolean;
  createdAt: string;
  /**
   * Optional avatar image URL returned by the backend profile endpoint.
   * When absent, or when the image fails to load, the UI falls back to a
   * deterministic initial-letter badge.
   */
  avatarUrl?: string | null;
  wallets: Wallet[];
}

/** Trimmed token, or null when the value cannot be a bearer token. */
export function normalizeToken(value: unknown): string | null {
  if (typeof value !== "string") return null;
  const token = value.trim();
  return token && !/\s/.test(token) ? token : null;
}

async function postJson<T>(path: string, payload: unknown): Promise<T> {
  const response = await fetch(`${API_BASE_URL}${path}`, {
    method: "POST",
    headers: { "Content-Type": "application/json" },
    body: JSON.stringify(payload),
  });
  const body = (await response.json().catch(() => null)) as
    | { data?: T; message?: string }
    | null;
  if (!response.ok) {
    throw new Error(body?.message || `Request failed (${response.status})`);
  }
  return (body?.data ?? body) as T;
}

export interface NonceChallenge {
  nonce: string;
  /** Exact text the wallet has to sign. */
  message: string;
}

export function requestNonce(publicKey: string): Promise<NonceChallenge> {
  return postJson<NonceChallenge>("/auth/nonce", { publicKey });
}

export function walletLogin(credentials: {
  publicKey: string;
  signature: string;
  nonce: string;
}): Promise<{ accessToken: string }> {
  return postJson<{ accessToken: string }>("/auth/wallet/login", credentials);
}

/**
 * Error raised by the wallet auth helpers. Carries the backend `errorCode`
 * (e.g. `INVALID_NONCE`, `INVALID_SIGNATURE`) so the UI can react to the
 * specific outcome instead of string-matching messages.
 */
export class AuthError extends Error {
  readonly code: string | null;
  readonly status: number;

  constructor(message: string, code: string | null, status: number) {
    super(message);
    this.name = "AuthError";
    this.code = code;
    this.status = status;
  }
}

/** How a failed wallet login should be presented to the user. */
export type NonceOutcome = "expired" | "used" | "invalid" | "signature" | "other";

export function classifyAuthError(err: unknown): NonceOutcome {
  if (!(err instanceof AuthError)) return "other";
  if (err.code === "INVALID_SIGNATURE") return "signature";
  if (err.code === "INVALID_NONCE") {
    const msg = err.message.toLowerCase();
    if (msg.includes("expired")) return "expired";
    if (msg.includes("used")) return "used";
    return "invalid";
  }
  return "other";
}

/** Human-readable explanation for each wallet-login outcome. */
export function describeAuthError(err: unknown): string {
  switch (classifyAuthError(err)) {
    case "expired":
      return "This wallet check has expired. Request a new one and sign it again.";
    case "used":
      return "This wallet check was already used. Request a new one to continue.";
    case "invalid":
      return "The server rejected this wallet check. Request a new one and try again.";
    case "signature":
      return "The signature does not match this wallet and message. Make sure you signed the exact message with the same key, then try again.";
    default:
      if (err instanceof AuthError && err.status === 429)
        return "Too many attempts. Wait a minute and try again.";
      return err instanceof Error && err.message
        ? err.message
        : "Something went wrong. Please try again.";
  }
}

type Envelope<T> = { data?: T; message?: string; errorCode?: string } & Partial<T>;

/** POST JSON and unwrap the standard `{ data }` envelope, raising AuthError on failure. */
async function postJson<T>(path: string, payload: unknown, signal?: AbortSignal): Promise<T> {
  const res = await fetch(`${API_BASE_URL}${path}`, {
    method: "POST",
    headers: { "Content-Type": "application/json" },
    body: JSON.stringify(payload),
    signal,
  });
  let body: Envelope<T> | null = null;
  try {
    body = (await res.json()) as Envelope<T>;
  } catch {
    body = null;
  }
  if (!res.ok) {
    throw new AuthError(
      body?.message || `Request failed (${res.status})`,
      body?.errorCode ?? null,
      res.status,
    );
  }
  return (body?.data ?? body) as T;
}

export interface NonceChallenge {
  nonce: string;
  /** Exact text the wallet must sign. */
  message: string;
  expiresAt: string;
}

/** `POST /auth/nonce` — issue a one-time challenge for `publicKey`. */
export function requestNonce(publicKey: string, signal?: AbortSignal): Promise<NonceChallenge> {
  return postJson<NonceChallenge>("/auth/nonce", { publicKey }, signal);
}

export interface WalletLoginResult {
  accessToken: string;
  refreshToken: string;
  user: { id: string; email: string | null; username: string | null };
}

/**
 * `POST /auth/wallet/login` — verify the wallet's signature over the nonce
 * message. Creates the account on first use and returns session tokens.
 */
export function walletLogin(
  credentials: { publicKey: string; signature: string; nonce: string },
  signal?: AbortSignal,
): Promise<WalletLoginResult> {
  return postJson<WalletLoginResult>("/auth/wallet/login", credentials, signal);
}

/**
 * Fetch the currently authenticated user from `GET /auth/me`.
 *
 * The backend wraps every successful response in the standard envelope
 * `{ success, statusCode, data, timestamp, path }` (see
 * `ResponseEnvelopeInterceptor`), so we read `body.data`. We fall back to
 * the raw body in case the envelope is ever absent.
 */
export async function fetchCurrentUser(token: string): Promise<User> {
  const response = await fetch(`${API_BASE_URL}/auth/me`, {
    headers: {
      Authorization: `Bearer ${token}`,
    },
    cache: "no-store",
  });

  if (!response.ok) {
    const body = (await response.json()) as { message?: string };
    throw new Error(
      body?.message || `Failed to load user profile (${response.status})`,
    );
  }

  const body = (await response.json()) as {
    data?: unknown;
    [key: string]: unknown;
  };
  const data = body?.data ?? body;
  return data as User;
}
