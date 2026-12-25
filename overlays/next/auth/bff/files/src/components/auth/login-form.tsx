"use client";

import Link from "next/link";
import { useRouter } from "next/navigation";
import { useEffect, useId, useRef, useState, type FormEvent } from "react";
import { SecondFactorForm } from "@/components/auth/second-factor-form";
import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/input";
import { Label } from "@/components/ui/label";
import { needsSecondFactor, useLogin } from "@/lib/query/hooks";

export function LoginForm() {
  const id = useId();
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
      <div className="space-y-2">
        <Label htmlFor={`${id}-email`}>Email</Label>
        <Input
          id={`${id}-email`}
          type="email"
          autoComplete="email"
          required
          value={email}
          onChange={(event) => setEmail(event.target.value)}
          className="h-11"
        />
      </div>
      <div className="space-y-2">
        <Label htmlFor={`${id}-password`}>Password</Label>
        <Input
          id={`${id}-password`}
          ref={passwordInput}
          type="password"
          autoComplete="current-password"
          required
          value={password}
          onChange={(event) => setPassword(event.target.value)}
          className="h-11"
        />
      </div>
      {error ? (
        <p role="alert" className="text-sm text-destructive">
          {error}
        </p>
      ) : null}
      <Button
        type="submit"
        disabled={login.isPending}
        className="h-11 w-full"
      >
        {login.isPending ? "Signing in..." : "Sign in"}
      </Button>
      <p className="text-sm text-muted-foreground">
        No account?{" "}
        <Link href="/signup" className="underline">
          Create one
        </Link>
      </p>
    </form>
  );
}
