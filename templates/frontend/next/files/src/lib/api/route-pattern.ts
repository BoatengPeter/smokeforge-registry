// The {name} form every stack shares: "[id]", "[...path]", and "[[...slug]]"
// become "{id}", "{path}", and "{slug}".
export function routePattern(route: string): string {
  return route.replace(/\[{1,2}(?:\.\.\.)?([^\]]+)\]{1,2}/g, "{$1}");
}
