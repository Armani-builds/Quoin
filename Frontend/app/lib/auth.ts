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

/** How long a profile request may run before it is aborted. */
export const PROFILE_TIMEOUT_MS = 10_000;

export class ApiError extends Error {
  readonly status: number;

  constructor(message: string, status: number) {
    super(message);
    this.name = "ApiError";
    this.status = status;
  }
}

/** True when the server rejected the session, so the token should be dropped. */
export function isUnauthorized(err: unknown): boolean {
  return err instanceof ApiError && err.status === 401;
}

function isOptionalString(value: unknown): boolean {
  return value === null || value === undefined || typeof value === "string";
}

function parseWallet(value: unknown): Wallet | null {
  if (typeof value !== "object" || value === null) return null;
  const w = value as Record<string, unknown>;
  if (
    typeof w.id !== "string" ||
    typeof w.publicKey !== "string" ||
    typeof w.isPrimary !== "boolean" ||
    !isOptionalString(w.lastUsed)
  ) {
    return null;
  }
  return {
    id: w.id,
    publicKey: w.publicKey,
    isPrimary: w.isPrimary,
    lastUsed: (w.lastUsed as string | undefined) ?? null,
  };
}

/** Check the profile response before anything renders it. */
export function parseUser(value: unknown): User {
  const invalid = new ApiError("The server returned an invalid profile.", 200);
  if (typeof value !== "object" || value === null) throw invalid;
  const u = value as Record<string, unknown>;
  if (
    typeof u.id !== "string" ||
    typeof u.isActive !== "boolean" ||
    typeof u.createdAt !== "string" ||
    !isOptionalString(u.email) ||
    !isOptionalString(u.username) ||
    !isOptionalString(u.avatarUrl) ||
    !Array.isArray(u.wallets)
  ) {
    throw invalid;
  }
  const wallets = u.wallets.map(parseWallet);
  if (wallets.some((wallet) => wallet === null)) throw invalid;
  return {
    id: u.id,
    isActive: u.isActive,
    createdAt: u.createdAt,
    email: (u.email as string | undefined) ?? null,
    username: (u.username as string | undefined) ?? null,
    avatarUrl: (u.avatarUrl as string | undefined) ?? null,
    wallets: wallets as Wallet[],
  };
}

/**
 * Fetch the currently authenticated user from `GET /auth/me`.
 *
 * The backend wraps every successful response in the standard envelope
 * `{ success, statusCode, data, timestamp, path }` (see
 * `ResponseEnvelopeInterceptor`), so we read `body.data`. We fall back to
 * the raw body in case the envelope is ever absent.
 *
 * Aborts when `signal` does, or after PROFILE_TIMEOUT_MS.
 */
export async function fetchCurrentUser(
  token: string,
  signal?: AbortSignal,
): Promise<User> {
  const controller = new AbortController();
  let timedOut = false;
  const timer = setTimeout(() => {
    timedOut = true;
    controller.abort();
  }, PROFILE_TIMEOUT_MS);
  const cancel = () => controller.abort();
  signal?.addEventListener("abort", cancel, { once: true });
  if (signal?.aborted) cancel();

  try {
    return await requestCurrentUser(token, controller.signal);
  } catch (err) {
    if (timedOut) {
      throw new ApiError("The request timed out. Please try again.", 0);
    }
    throw err;
  } finally {
    clearTimeout(timer);
    signal?.removeEventListener("abort", cancel);
  }
}

async function requestCurrentUser(
  token: string,
  signal: AbortSignal,
): Promise<User> {
  const response = await fetch(`${API_BASE_URL}/auth/me`, {
    headers: {
      Authorization: `Bearer ${token}`,
    },
    cache: "no-store",
    signal,
  });

  if (!response.ok) {
    const body = (await response.json().catch(() => null)) as {
      message?: string;
    } | null;
    throw new ApiError(
      body?.message || `Failed to load user profile (${response.status})`,
      response.status,
    );
  }

  const body = (await response.json()) as {
    data?: unknown;
    [key: string]: unknown;
  };
  const data = body?.data ?? body;
  return parseUser(data);
}
