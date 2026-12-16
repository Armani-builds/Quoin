import React, { useEffect, useRef, useState } from 'react';

export interface LoginFormProps {
  onSubmit?: (credentials: { publicKey: string; signature: string; nonce: string }) => Promise<void> | void;
}

type FieldKey = 'publicKey' | 'signature' | 'nonce';
type FieldErrors = Partial<Record<FieldKey, string>>;

const FIELD_ORDER: FieldKey[] = ['publicKey', 'signature', 'nonce'];

function validate(values: Record<FieldKey, string>): FieldErrors {
  const errors: FieldErrors = {};
  if (!values.publicKey.trim()) errors.publicKey = 'Stellar public key is required.';
  else if (!/^G[A-Z0-9]{55}$/.test(values.publicKey))
    errors.publicKey = 'Invalid Stellar public key format.';
  if (!values.signature.trim()) errors.signature = 'Signature is required.';
  if (!values.nonce.trim()) errors.nonce = 'Nonce is required.';
  return errors;
}

export const LoginForm: React.FC<LoginFormProps> = ({ onSubmit }) => {
  const [publicKey, setPublicKey] = useState('');
  const [signature, setSignature] = useState('');
  const [nonce, setNonce] = useState('');
  const [error, setError] = useState<string | null>(null);
  const [fieldErrors, setFieldErrors] = useState<FieldErrors>({});
  const [submitting, setSubmitting] = useState(false);

  // State updates are async, so a fast double-click/double-Enter can fire a
  // second submit before `submitting` re-renders the button as disabled. The
  // ref is set synchronously and blocks that second call.
  const inFlightRef = useRef(false);
  const mountedRef = useRef(true);
  const errorRef = useRef<HTMLDivElement | null>(null);
  const inputRefs = useRef<Partial<Record<FieldKey, HTMLInputElement | null>>>({});

  useEffect(() => {
    mountedRef.current = true;
    return () => {
      mountedRef.current = false;
    };
  }, []);

  const handleSubmit = async (e: React.FormEvent<HTMLFormElement>) => {
    e.preventDefault();
    if (inFlightRef.current) return;
    setError(null);

    const found = validate({ publicKey, signature, nonce });
    setFieldErrors(found);
    const firstInvalid = FIELD_ORDER.find((key) => found[key]);
    if (firstInvalid) {
      inputRefs.current[firstInvalid]?.focus();
      return;
    }

    inFlightRef.current = true;
    setSubmitting(true);
    try {
      if (onSubmit) {
        await onSubmit({ publicKey, signature, nonce });
      }
    } catch (err) {
      if (!mountedRef.current) return;
      const message =
        err instanceof Error && err.message
          ? err.message
          : 'Login failed. Please check your credentials and try again.';
      setError(message);
      // Move focus to the error so it is announced and the user can tab
      // straight back into the (re-enabled) fields to retry.
      window.setTimeout(() => errorRef.current?.focus(), 0);
    } finally {
      // Always release the guard so a failed attempt can be retried.
      inFlightRef.current = false;
      if (mountedRef.current) setSubmitting(false);
    }
  };

  const fieldProps = (key: FieldKey, autoComplete: string) => {
    const message = fieldErrors[key];
    return {
      id: key,
      name: key,
      type: 'text',
      ref: (el: HTMLInputElement | null) => {
        inputRefs.current[key] = el;
      },
      autoComplete,
      autoCapitalize: 'none',
      autoCorrect: 'off',
      spellCheck: false,
      required: true,
      'aria-required': true,
      'aria-invalid': message ? true : undefined,
      'aria-describedby': message ? `${key}-error` : undefined,
      'aria-errormessage': message ? `${key}-error` : undefined,
      disabled: submitting,
    } as const;
  };

  const renderFieldError = (key: FieldKey) =>
    fieldErrors[key] ? (
      <p id={`${key}-error`} className="login-field-error" style={{ color: 'red', margin: '0.25rem 0 0' }}>
        {fieldErrors[key]}
      </p>
    ) : null;

  const clearFieldError = (key: FieldKey) => {
    if (fieldErrors[key]) setFieldErrors((prev) => ({ ...prev, [key]: undefined }));
  };

  return (
    <form onSubmit={handleSubmit} noValidate aria-busy={submitting}>
      {error && (
        <div
          ref={errorRef}
          role="alert"
          tabIndex={-1}
          className="login-error"
          style={{ color: 'red', marginBottom: '1rem' }}
        >
          {error}
        </div>
      )}

      <div>
        <label htmlFor="publicKey">Stellar Public Key</label>
        <input
          {...fieldProps('publicKey', 'username')}
          value={publicKey}
          onChange={(e) => {
            setPublicKey(e.target.value);
            clearFieldError('publicKey');
          }}
        />
        {renderFieldError('publicKey')}
      </div>

      <div>
        <label htmlFor="signature">Signature</label>
        <input
          {...fieldProps('signature', 'off')}
          value={signature}
          onChange={(e) => {
            setSignature(e.target.value);
            clearFieldError('signature');
          }}
        />
        {renderFieldError('signature')}
      </div>

      <div>
        <label htmlFor="nonce">Nonce</label>
        <input
          {...fieldProps('nonce', 'off')}
          value={nonce}
          onChange={(e) => {
            setNonce(e.target.value);
            clearFieldError('nonce');
          }}
        />
        {renderFieldError('nonce')}
      </div>

      <button type="submit" disabled={submitting} aria-busy={submitting}>
        {submitting ? 'Logging in...' : 'Log in'}
      </button>
    </form>
  );
};

export default LoginForm;
