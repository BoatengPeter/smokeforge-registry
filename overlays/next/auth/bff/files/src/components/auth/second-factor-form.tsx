"use client";

import { useEffect, useId, useRef, useState, type FormEvent } from "react";
import { useCompleteLogin } from "@/lib/query/hooks";

const FIELDS = {
  code: {
    label: "Authentication code",
    help: "Enter the 6-digit code from your authenticator app.",
    switchLabel: "Use a recovery code",
    input: { autoComplete: "one-time-code", inputMode: "numeric" },
  },
  recovery: {
    label: "Recovery code",
    help: "Enter one of the recovery codes you saved. Each code works once.",
    switchLabel: "Use an authentication code",
    input: { autoComplete: "off", autoCapitalize: "none" },
  },
} as const;

type SecondFactorFormProps = {
  onSuccess: () => void;
  /** The sign-in cannot continue with this challenge; the password is needed again. */
  onRestart: (reason?: string) => void;
};

export function SecondFactorForm({ onSuccess, onRestart }: SecondFactorFormProps) {
  const login = useCompleteLogin();
  const [mode, setMode] = useState<keyof typeof FIELDS>("code");
  const [code, setCode] = useState("");
  const input = useRef<HTMLInputElement>(null);
  const id = useId();
  const field = FIELDS[mode];

  useEffect(() => {
    input.current?.focus();
  }, [mode]);

  function onSubmit(event: FormEvent<HTMLFormElement>) {
    event.preventDefault();
    login.mutate(
      { code },
      {
        onSuccess,
        onError: (error) => {
          // Only a malformed code or a rate limit leaves the challenge usable.
          if (error.status === 422 || error.status === 429) {
            input.current?.focus();
          } else {
            onRestart(error.message);
          }
        },
      },
    );
  }

  function switchMode() {
    login.reset();
    setCode("");
    setMode(mode === "code" ? "recovery" : "code");
  }

  return (
    <form onSubmit={onSubmit} className="space-y-4">
      <h2 className="text-lg font-semibold">Two-factor authentication</h2>
      <p id={`${id}-help`} className="text-sm text-muted-foreground">
        {field.help}
      </p>
      <label className="block text-sm font-medium">
        {field.label}
        <input
          key={mode}
          ref={input}
          type="text"
          name="code"
          required
          spellCheck={false}
          {...field.input}
          value={code}
          onChange={(event) => setCode(event.target.value)}
          aria-invalid={login.error ? true : undefined}
          aria-describedby={login.error ? `${id}-help ${id}-error` : `${id}-help`}
          className="mt-1 w-full rounded-md border bg-background px-3 py-2"
        />
      </label>
      {login.error ? (
        <p id={`${id}-error`} role="alert" className="text-sm text-red-600">
          {login.error.message}
        </p>
      ) : null}
      <button
        type="submit"
        disabled={login.isPending}
        className="w-full rounded-md bg-foreground px-4 py-2 font-medium text-background disabled:opacity-50"
      >
        {login.isPending ? "Verifying..." : "Verify"}
      </button>
      <div className="flex flex-wrap justify-between gap-x-4 text-sm text-muted-foreground">
        <button
          type="button"
          disabled={login.isPending}
          onClick={switchMode}
          className="min-h-11 underline disabled:opacity-50"
        >
          {field.switchLabel}
        </button>
        <button
          type="button"
          disabled={login.isPending}
          onClick={() => onRestart()}
          className="min-h-11 underline disabled:opacity-50"
        >
          Start over
        </button>
      </div>
    </form>
  );
}
