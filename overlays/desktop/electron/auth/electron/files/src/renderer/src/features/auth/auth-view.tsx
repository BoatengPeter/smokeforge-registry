import { useId, useState, type FormEvent } from "react";

import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/input";
import { Label } from "@/components/ui/label";

import { useAuthSession, useLogin, useLogout, useRegister } from "./auth-hooks";

export function AuthView() {
  const id = useId();
  const session = useAuthSession();
  const login = useLogin();
  const register = useRegister();
  const logout = useLogout();
  const [email, setEmail] = useState("");
  const [password, setPassword] = useState("");
  const [mode, setMode] = useState<"login" | "register">("login");

  if (session.isLoading) {
    return <p className="mt-4 text-sm text-muted-foreground">Checking session...</p>;
  }

  if (session.data) {
    return (
      <section aria-label="Account" className="mt-4 grid justify-items-start gap-1">
        <p className="text-sm text-muted-foreground">Signed in</p>
        <p className="font-medium">{session.data.email}</p>
        <Button
          className="mt-3"
          disabled={logout.isPending}
          onClick={() => logout.mutate()}
          type="button"
          variant="outline"
        >
          {logout.isPending ? "Signing out..." : "Sign out"}
        </Button>
      </section>
    );
  }

  function submit(event: FormEvent<HTMLFormElement>) {
    event.preventDefault();
    const mutation = mode === "login" ? login : register;
    mutation.mutate({ email, password });
  }

  const error = login.error ?? register.error;

  return (
    <section aria-label="Authentication" className="mt-4 grid max-w-sm gap-4">
      <h2 className="text-sm font-semibold">{mode === "login" ? "Sign in" : "Create account"}</h2>
      <form className="grid gap-4" onSubmit={submit}>
        <div className="grid gap-2">
          <Label htmlFor={`${id}-email`}>Email</Label>
          <Input
            autoComplete="email"
            id={`${id}-email`}
            onChange={(event) => setEmail(event.target.value)}
            placeholder="Email"
            required
            type="email"
            value={email}
          />
        </div>
        <div className="grid gap-2">
          <Label htmlFor={`${id}-password`}>Password</Label>
          <Input
            autoComplete={mode === "login" ? "current-password" : "new-password"}
            id={`${id}-password`}
            minLength={mode === "register" ? 12 : 1}
            onChange={(event) => setPassword(event.target.value)}
            placeholder="Password"
            required
            type="password"
            value={password}
          />
        </div>
        {error ? (
          <p className="text-sm text-destructive" role="alert">
            {error.message}
          </p>
        ) : null}
        <Button disabled={login.isPending || register.isPending} type="submit">
          {mode === "login" ? "Sign in" : "Create account"}
        </Button>
      </form>
      <Button
        className="h-auto justify-self-start p-0"
        onClick={() => setMode(mode === "login" ? "register" : "login")}
        type="button"
        variant="link"
      >
        {mode === "login" ? "Need an account?" : "Already have an account?"}
      </Button>
    </section>
  );
}
