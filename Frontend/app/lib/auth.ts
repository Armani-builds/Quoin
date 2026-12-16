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

const BASE32 = "ABCDEFGHIJKLMNOPQRSTUVWXYZ234567";
/** StrKey version byte of an ed25519 public key (`G...`). */
const ED25519_PUBLIC_KEY_VERSION = 6 << 3;

/** CRC16-XModem, the checksum StrKey appends. */
function crc16(bytes: number[]): number {
  let crc = 0;
  for (const byte of bytes) {
    crc ^= byte << 8;
    for (let i = 0; i < 8; i += 1) {
      crc = crc & 0x8000 ? ((crc << 1) ^ 0x1021) & 0xffff : (crc << 1) & 0xffff;
    }
  }
  return crc;
}

/** Validates a Stellar public key's alphabet, version byte and checksum. */
export function isValidStellarPublicKey(key: string): boolean {
  if (key.length !== 56) return false;
  const bytes: number[] = [];
  let buffer = 0;
  let bits = 0;
  for (const char of key) {
    const index = BASE32.indexOf(char);
    if (index < 0) return false;
    buffer = ((buffer << 5) | index) & 0xfff;
    bits += 5;
    if (bits >= 8) {
      bits -= 8;
      bytes.push((buffer >> bits) & 0xff);
    }
  }
  // 56 characters decode to 1 version byte, 32 key bytes and 2 checksum bytes.
  const payload = bytes.slice(0, 33);
  const checksum = bytes[33] | (bytes[34] << 8);
  return payload[0] === ED25519_PUBLIC_KEY_VERSION && crc16(payload) === checksum;
}

export interface RegistrationFields {
  username: string;
  email: string;
  publicKey: string;
}

/** The form in the shape the API expects. */
export function normalizeRegistration({
  username,
  email,
  publicKey,
}: RegistrationFields): RegistrationFields {
  return {
    username: username.trim(),
    email: email.trim().toLowerCase(),
    publicKey: publicKey.trim().toUpperCase(),
  };
}

const FIELD_PATTERNS: [keyof RegistrationFields, RegExp][] = [
  ["publicKey", /public ?key/i],
  ["email", /email/i],
  ["username", /username/i],
];

/**
 * Attach the API's validation messages (`details`, or `message`) to the field
 * each one names.
 */
export function serverFieldErrors(body: {
  message?: string;
  details?: unknown;
}): Partial<RegistrationFields> {
  const messages = Array.isArray(body.details)
    ? body.details.filter((d): d is string => typeof d === "string")
    : body.message
      ? [body.message]
      : [];
  const errors: Partial<RegistrationFields> = {};
  for (const message of messages) {
    const match = FIELD_PATTERNS.find(([, pattern]) => pattern.test(message));
    if (match) errors[match[0]] ??= message;
  }
  return errors;
}
