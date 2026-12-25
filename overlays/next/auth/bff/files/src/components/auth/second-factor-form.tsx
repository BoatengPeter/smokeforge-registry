"use client";

import { useEffect, useId, useRef, useState, type FormEvent } from "react";
import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/input";
import { Label } from "@/components/ui/label";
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
      <div className="space-y-2">
        <Label htmlFor={`${id}-code`}>{field.label}</Label>
        <Input
          key={mode}
          id={`${id}-code`}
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
          className="h-11"
        />
      </div>
      {login.error ? (
        <p id={`${id}-error`} role="alert" className="text-sm text-destructive">
          {login.error.message}
        </p>
      ) : null}
      <Button
        type="submit"
        disabled={login.isPending}
        className="h-11 w-full"
      >
        {login.isPending ? "Verifying..." : "Verify"}
      </Button>
      <div className="flex flex-wrap justify-between gap-x-4 text-sm text-muted-foreground">
        <Button
          type="button"
          disabled={login.isPending}
          onClick={switchMode}
          variant="link"
          className="h-11 px-0 text-muted-foreground"
        >
          {field.switchLabel}
        </Button>
        <Button
          type="button"
          disabled={login.isPending}
          onClick={() => onRestart()}
          variant="link"
          className="h-11 px-0 text-muted-foreground"
        >
          Start over
        </Button>
      </div>
    </form>
  );
}
