/** @jest-environment node */

import { enabledFeatures, generatedFeatures } from "@/server/lifecycle";

describe("lifecycle", () => {
  it("names enabled features without their values", () => {
    expect(enabledFeatures({})).toEqual(generatedFeatures);
    expect(
      enabledFeatures({ NEXT_PUBLIC_API_URL: "https://api.example.com" }),
    ).toEqual(["external_api", ...generatedFeatures]);
  });

  it("lists each generated feature as one name", () => {
    for (const feature of generatedFeatures) {
      expect(feature).toMatch(/^[a-z][a-z0-9:-]*$/);
    }
  });
});
