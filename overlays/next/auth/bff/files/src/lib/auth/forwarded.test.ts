import { forwardedHeaders } from "./forwarded";

describe("forwardedHeaders", () => {
  it("passes the whole address chain to the API", () => {
    expect(forwardedHeaders(new Map([["x-forwarded-for", "198.51.100.7, 10.0.0.2"]]) as never)).toEqual({
      "X-Forwarded-For": "198.51.100.7, 10.0.0.2",
    });
  });

  it("adds nothing when the address is unknown", () => {
    expect(forwardedHeaders(new Map() as never)).toEqual({});
  });
});
