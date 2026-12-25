import { z } from "zod";
import { isLocale, isTimeZone } from "./format/date-settings";

const emptyAsUnset = (value: unknown) => (value === "" ? undefined : value);

const optionalUrl = z.preprocess(
  emptyAsUnset,
  z.string().url().optional(),
);

const envSchema = z.object({
  NEXT_PUBLIC_APP_URL: z.string().url().default("http://localhost:3000"),
  NEXT_PUBLIC_API_URL: optionalUrl,
  NEXT_PUBLIC_APP_LOCALE: z.preprocess(
    emptyAsUnset,
    z.string().refine(isLocale, "Use a BCP 47 locale such as en-US or en-GB").default("en-US"),
  ),
  NEXT_PUBLIC_APP_TIME_ZONE: z.preprocess(
    emptyAsUnset,
    z.string().refine(isTimeZone, "Use an IANA time zone such as UTC or Africa/Accra").default("UTC"),
  ),
});

const parsed = envSchema.safeParse({
  NEXT_PUBLIC_APP_URL: process.env.NEXT_PUBLIC_APP_URL,
  NEXT_PUBLIC_API_URL: process.env.NEXT_PUBLIC_API_URL,
  NEXT_PUBLIC_APP_LOCALE: process.env.NEXT_PUBLIC_APP_LOCALE,
  NEXT_PUBLIC_APP_TIME_ZONE: process.env.NEXT_PUBLIC_APP_TIME_ZONE,
});

if (!parsed.success) {
  throw new Error(`Invalid environment: ${parsed.error.message}`);
}

export const env = parsed.data;
