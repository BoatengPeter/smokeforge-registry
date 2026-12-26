# React and TanStack Query

The shapes from [SKILL.md](SKILL.md) in React. Adapt the names to the project's design system.

## The wrapper

```tsx
type Shape = "table" | "cards" | "form" | "record" | "grid";

export function Loaded<T>({
  query,
  skeleton = "table",
  children,
}: {
  query: UseQueryResult<T>;
  skeleton?: Shape;
  children: (data: T) => ReactNode;
}) {
  const { data, error, isRefetchError, refetch } = query;

  if (data !== undefined) {
    return (
      <>
        {isRefetchError ? <RefreshFailed onRetry={() => void refetch()} /> : null}
        {children(data)}
      </>
    );
  }
  if (error) return <LoadFailure error={error} onRetry={() => void refetch()} />;
  return <DelayedSkeleton shape={skeleton} />;
}
```

- `DelayedSkeleton` renders nothing for the first 150 ms (a `setTimeout` in an effect), then the shape. It carries `aria-busy` and a hidden `role="status"`.
- `LoadFailure` maps forbidden and record not-found to the app's not-found, and invalidates the session query before `onRetry`.
- Use the same `skeleton` shape for the page's `Suspense` fallback, so the two never differ.

## Keeping content while it reloads

```ts
useQuery({ queryKey: ["students", filters], queryFn, placeholderData: keepPreviousData });
```

Dim the area with `aria-busy={query.isPlaceholderData}` and a CSS rule such as `aria-busy:opacity-50`.

## Query client defaults

```ts
new QueryClient({ defaultOptions: { queries: { retry: 1, staleTime: 30_000 }, mutations: { retry: 0 } } });
```

## Saving

```tsx
<Button disabled={mutation.isPending} onClick={() => mutation.mutate(values)}>
  {mutation.isPending ? <Spinner /> : null}
  {label}
</Button>
```

## Tests (Jest and Testing Library)

- Skeleton: with fake timers, nothing at 100 ms, the shape at 200 ms.
- Failure: Try again re-runs the request and invalidates the session.
- Refresh: change the filter, and the old rows are still there, with `aria-busy`, until the new response.
- Failed refresh: make the second response fail, and "Couldn't refresh" appears above the old rows.
- Empty: each kind renders its words; the next step is absent for a person who can't take it.
- Saving: two quick clicks send one request.
