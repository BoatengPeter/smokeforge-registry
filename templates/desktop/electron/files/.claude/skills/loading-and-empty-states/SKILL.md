---
name: loading-and-empty-states
description: How a screen behaves while data loads, when it is empty, when loading fails, and while an action saves. Use when building or reviewing any screen that fetches data (a list, table, dashboard, record or search), when adding skeletons, spinners or empty states, or when auditing an app's waiting and empty screens.
---

# Loading and empty states

Every **data area** (a region filled from one request) is always in exactly one of six **states**. A screen is done when each data area renders all six on purpose, and none of them leaves a blank, a forever spinner or a layout jump.

| State | What the person sees |
| --- | --- |
| **First load** | A skeleton shaped like the content |
| **Loaded** | The content |
| **Empty** | An empty panel of the right kind |
| **Failed** | A plain message and **Try again** |
| **Refreshing** | The old content, dimmed, until the new arrives |
| **Saving** (an action) | The button is busy and can't be pressed twice |

## Steps

1. **Inventory.** List every data area on the screens in scope. Done when each has its request and its six states named.
2. **One wrapper.** Route every data area through one shared component that takes the request and a skeleton shape and renders loading, failure or content. Done when no screen hand-rolls its own `if (loading)`.
3. **Apply the rules below** to each state of each data area. Done when every rule holds for every area, checked against the audit recipe.
4. **Test each state.** For each shared piece, a test per state: skeleton after the delay, content, each empty kind, failure with Try again, refresh keeps old rows, failed refresh notice, busy button. Done when the tests go red if the rule is broken.

For React with TanStack Query, the wrapper, hooks and tests are in [REACT.md](REACT.md).

## Rules

### First load
- **Skeletons are shaped like the content** they stand for, from a small shared set: **table** (header and rows), **card list**, **form** (labels and fields), **record** (title, facts, sections) and **grid** (such as a week or calendar). One generic block for everything makes the page jump when content lands.
- Each page picks the shape of what it shows: look at the loaded page before choosing.
- The skeleton keeps the page's frame: the heading, back link and tabs render at once; only the data area waits.
- **Delay** the skeleton by about 150 ms, so a quick load shows nothing instead of a flash.
- The skeleton has `aria-busy="true"` and a visually hidden `role="status"` reading "Loading".
- The shared skeletons live with the shared UI components, never inside one feature's folder.

### Empty
Pick the **kind** first; each reads differently:

| Kind | When | Says | Offers |
| --- | --- | --- | --- |
| **First use** | Nothing has been made yet | What will appear here | One next step, such as "Add the first Class" |
| **No match** | A search or filter found nothing | That nothing matched | Clear the search or filters |
| **Nothing yet** | Empty by nature, such as no messages today | One plain sentence | Nothing |
| **Not allowed** | The person may not see or do this | Nothing about why | No button; a direct link shows the app's "not found" |

- Use the design system's empty panel (title, one sentence, optional action) for every empty list or section: one pattern, app-wide.
- Show a next step only to someone who can take it. Someone who can't sees the panel with no button, and no note about permissions.

### Failed
- A plain message saying what didn't load, and **Try again**, which re-runs the request.
- **Try again** first re-checks the session, so an ended session goes to sign-in instead of failing again.
- Forbidden, and not-found under a record, show the app's plain "not found": the same answer whether the thing is missing or hidden.
- Retry at most once automatically, so the failure shows within seconds.

### Refreshing
- A change of search, filter, page, sort or date **keeps the old content**, dimmed with `aria-busy`, until the new arrives. Going back to the skeleton loses the person's place.
- **Stale and failed**: when a background refresh fails over content already shown, keep the content and show a small inline "Couldn't refresh" with **Try again** above it. Data that silently stops updating is worse than an error.

### Saving
- While an action runs, its button is disabled and shows a spinner inside it; the label stays.
- A second press sends nothing. The form keeps what was typed if the action fails.
- Success and failure each say so where the person is looking: inline for a form, a toast for a row action.

## Audit recipe

Search the app for each of these; every hit is a finding:
- One skeleton component imported by most pages: the shapes are missing.
- Bare text for an empty list (`<p>{…none…}</p>`, "No items", "Nothing here") instead of the empty panel.
- Empty panels with no next step on lists people create from scratch.
- List queries whose key changes with a search, filter or page but don't keep previous data.
- A wrapper that shows data whenever it has some, with no notice when a refresh failed.
- Spinners with no end: a loading flag with no failure branch beside it.
- Buttons that send a request without a busy state.
- Messages that tell a person their role can't see something.
