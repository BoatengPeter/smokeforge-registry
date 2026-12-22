"use client";

import Link from "next/link";
import { useRouter } from "next/navigation";
import { useEffect, useRef, useState, type FormEvent } from "react";
import { SecondFactorForm } from "@/components/auth/second-factor-form";
import { needsSecondFactor, useLogin } from "@/lib/query/hooks";

export function LoginForm() {
  const router = useRouter();
  const login = useLogin();
  const [email, setEmail] = useState("");
  const [password, setPassword] = useState("");
  const [step, setStep] = useState<"password" | "second-factor">("password");
  const [restartReason, setRestartReason] = useState<string>();
  const passwordInput = useRef<HTMLInputElement>(null);
  const restarted = useRef(false);
  const error = login.error?.message ?? restartReason;

  useEffect(() => {
    if (step === "password" && restarted.current) passwordInput.current?.focus();
  }, [step]);

  function onSubmit(event: FormEvent<HTMLFormElement>) {
    event.preventDefault();
    setRestartReason(undefined);
    login.mutate(
      { email, password },
      {
        onSuccess: (result) => {
          if (needsSecondFactor(result)) {
            setPassword("");
            setStep("second-factor");
          } else {
            router.replace("/dashboard");
          }
        },
      },
    );
  }

  if (step === "second-factor") {
    return (
      <SecondFactorForm
        onSuccess={() => router.replace("/dashboard")}
        onRestart={(reason) => {
          restarted.current = true;
          setRestartReason(reason);
          setStep("password");
        }}
      />
    );
  }

  return (
    <form onSubmit={onSubmit} className="space-y-4">
      <label className="block text-sm font-medium">
        Email
        <input
          type="email"
          autoComplete="email"
          required
          value={email}
          onChange={(event) => setEmail(event.target.value)}
          className="mt-1 w-full rounded-md border bg-background px-3 py-2"
        />
      </label>
      <label className="block text-sm font-medium">
        Password
        <input
          ref={passwordInput}
          type="password"
          autoComplete="current-password"
          required
          value={password}
          onChange={(event) => setPassword(event.target.value)}
          className="mt-1 w-full rounded-md border bg-background px-3 py-2"
        />
      </label>
      {error ? (
        <p role="alert" className="text-sm text-red-600">
          {error}
        </p>
      ) : null}
      <button
        type="submit"
        disabled={login.isPending}
        className="w-full rounded-md bg-foreground px-4 py-2 font-medium text-background disabled:opacity-50"
      >
        {login.isPending ? "Signing in..." : "Sign in"}
      </button>
      <p className="text-sm text-muted-foreground">
        No account?{" "}
        <Link href="/signup" className="underline">
          Create one
        </Link>
      </p>
    </form>
  );
}
