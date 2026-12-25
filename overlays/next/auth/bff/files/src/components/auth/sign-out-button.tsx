"use client";

import { useRouter } from "next/navigation";
import { Button } from "@/components/ui/button";
import { useLogout } from "@/lib/query/hooks";

export function SignOutButton() {
  const router = useRouter();
  const logout = useLogout();

  return (
    <Button
      type="button"
      disabled={logout.isPending}
      onClick={() =>
        logout.mutate({}, { onSuccess: () => router.replace("/login") })
      }
      variant="outline"
    >
      {logout.isPending ? "Signing out..." : "Sign out"}
    </Button>
  );
}
