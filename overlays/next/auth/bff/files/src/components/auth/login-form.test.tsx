import { QueryClientProvider } from "@tanstack/react-query";
import { fireEvent, render, screen, waitFor } from "@testing-library/react";
import { LoginForm } from "@/components/auth/login-form";
import { makeQueryClient } from "@/lib/query/client";

const replace = jest.fn();

jest.mock("next/navigation", () => ({ useRouter: () => ({ replace }) }));

const bff = jest.fn();
let queryClient: ReturnType<typeof makeQueryClient>;

function answer(status: number, body: unknown) {
  bff.mockResolvedValueOnce({ ok: status < 400, status, json: async () => body });
}

function sentCode() {
  const [url, init] = bff.mock.lastCall;

  return [url, JSON.parse(init.body)];
}

async function reachSecondStep() {
  render(
    <QueryClientProvider client={queryClient}>
      <LoginForm />
    </QueryClientProvider>,
  );
  fireEvent.change(screen.getByLabelText("Email"), { target: { value: "ada@example.com" } });
  fireEvent.change(screen.getByLabelText("Password"), { target: { value: "correct horse" } });
  answer(202, { data: { status: "second_factor_required", expires_in: 300 } });
  fireEvent.click(screen.getByRole("button", { name: "Sign in" }));

  return screen.findByLabelText("Authentication code");
}

function submit(field: HTMLElement, code: string) {
  fireEvent.change(field, { target: { value: code } });
  fireEvent.click(screen.getByRole("button", { name: "Verify" }));
}

beforeEach(() => {
  bff.mockReset();
  queryClient = makeQueryClient();
  global.fetch = bff as unknown as typeof fetch;
});

// Stops the cache's garbage-collection timers, which would keep Jest alive.
afterEach(() => queryClient.clear());

describe("LoginForm", () => {
  it("goes to the dashboard after a password-only sign-in", async () => {
    render(
      <QueryClientProvider client={queryClient}>
        <LoginForm />
      </QueryClientProvider>,
    );
    answer(200, { data: { id: "1", email: "ada@example.com" } });
    fireEvent.change(screen.getByLabelText("Email"), { target: { value: "ada@example.com" } });
    fireEvent.change(screen.getByLabelText("Password"), { target: { value: "correct horse" } });
    fireEvent.click(screen.getByRole("button", { name: "Sign in" }));

    await waitFor(() => expect(replace).toHaveBeenCalledWith("/dashboard"));
  });

  it("switches to a focused code field when a second factor is required", async () => {
    const field = await reachSecondStep();

    expect(field).toHaveFocus();
    expect(field).toHaveAttribute("autocomplete", "one-time-code");
    expect(field).toHaveAttribute("inputmode", "numeric");
    expect(field).toHaveAccessibleDescription(/authenticator app/i);
    expect(screen.queryByLabelText("Password")).not.toBeInTheDocument();
    expect(replace).not.toHaveBeenCalled();
  });

  it("signs in with a code", async () => {
    const field = await reachSecondStep();
    answer(200, { data: { id: "1", email: "ada@example.com" } });

    submit(field, "123456");

    await waitFor(() => expect(replace).toHaveBeenCalledWith("/dashboard"));
    expect(sentCode()).toEqual(["/api/auth/login/totp", { code: "123456" }]);
  });

  it("signs in with a recovery code", async () => {
    await reachSecondStep();
    fireEvent.click(screen.getByRole("button", { name: "Use a recovery code" }));
    const field = screen.getByLabelText("Recovery code");
    expect(field).toHaveFocus();
    expect(field).not.toHaveAttribute("inputmode", "numeric");
    answer(200, { data: { id: "1", email: "ada@example.com" } });

    submit(field, "a1b2c3d4e5");

    await waitFor(() => expect(replace).toHaveBeenCalledWith("/dashboard"));
    expect(sentCode()).toEqual(["/api/auth/login/totp", { code: "a1b2c3d4e5" }]);
  });

  it("returns to the password step with the reason after a wrong code", async () => {
    const field = await reachSecondStep();
    answer(401, { error: { code: "invalid_code", message: "That code is wrong." } });

    submit(field, "000000");

    expect(await screen.findByRole("alert")).toHaveTextContent("That code is wrong.");
    expect(screen.getByLabelText("Email")).toHaveValue("ada@example.com");
    expect(screen.getByLabelText("Password")).toHaveValue("");
    expect(screen.getByLabelText("Password")).toHaveFocus();
  });

  it("stays on the code step when attempts are limited", async () => {
    const field = await reachSecondStep();
    answer(429, { error: { code: "rate_limited", message: "Try again in 12 seconds." } });

    submit(field, "123456");

    expect(await screen.findByRole("alert")).toHaveTextContent("Try again in 12 seconds.");
    expect(field).toBeInTheDocument();
    expect(field).toHaveAttribute("aria-invalid", "true");
    expect(field).toHaveAccessibleDescription(/12 seconds/);
  });
});
