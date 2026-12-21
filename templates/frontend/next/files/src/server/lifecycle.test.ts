/** @jest-environment node */

import { enabledFeatures } from "@/server/lifecycle";

describe("lifecycle", () => {
  it("names enabled features without their values", () => {
    expect(enabledFeatures({})).toEqual([]);
    expect(
      enabledFeatures({ NEXT_PUBLIC_API_URL: "https://api.example.com" }),
    ).toEqual(["external_api"]);
  });
});
