---
title: Inkdown demo
author: Inkdown
tags: [markdown, gtk, demo]
---

# Inkdown showcase

## Second level

### Third level

#### Fourth level

##### Fifth level

###### Sixth level

Text can be **bold**, *italic*, ~~struck through~~ or `inline code`. Links go
to [the web](https://commonmark.org), to [a heading below](#tables), or to
[a file next to this one](../README.md). Footnotes work too.[^1]

[^1]: This is the footnote text, rendered at the bottom of the page.

## Lists

- Fruit
  - Apples
    - Granny Smith
    - Pink Lady
  - Pears
- Vegetables
  1. Carrots
  2. Leeks

3. Ordered lists can start at three
4. and keep counting
   1. with a nested ordered list
   2. inside

- [x] Write the renderer
- [x] Add search
- [ ] Ship it

## Quotes and alerts

> A plain blockquote.
>
> > With a nested quote inside.

> [!NOTE]
> Useful information that users should know, even when skimming.

> [!TIP]
> Helpful advice for doing things better or more easily.

> [!IMPORTANT]
> Key information users need to know to achieve their goal.

> [!WARNING]
> Urgent info that needs immediate user attention to avoid problems.

> [!CAUTION]
> Advises about risks or negative outcomes of certain actions.

## Code

```rust
fn main() {
    let name = "Inkdown";
    println!("Hello from {name}!");
}
```

```python
def fib(n: int) -> int:
    return n if n < 2 else fib(n - 1) + fib(n - 2)

print([fib(i) for i in range(10)])
```

```json
{ "name": "inkdown", "version": "0.1.0", "features": ["rich", "split", "text"] }
```

A one-line command, editable at the prompt before it runs:

```bash
ls -la
```

A multi-line block, printed first and run on Enter:

```bash
echo "Working in $(pwd)"
for f in *.md; do
  wc -l "$f"
done
```

## Diagrams

```mermaid
flowchart LR
    A[Open file] --> B{Markdown?}
    B -- yes --> C[Render]
    B -- no --> D[Show as text]
    C --> E[Watch for changes]
```

```mermaid
sequenceDiagram
    participant U as User
    participant I as Inkdown
    participant T as Terminal
    U->>I: Click ▶ on a bash block
    I->>T: Open with command at prompt
    U->>T: Press Enter
    T-->>U: Output
```

## Tables

| Left | Center | Right |
| :--- | :----: | ----: |
| apples | 3 | 1.20 |
| pears | 12 | 0.85 |
| a much longer cell | x | 100.00 |

---

## Images and HTML

![logo](inkdown.png)

Inline HTML: a<br>b

Emoji: 🎉 🚀 📝 ✅ 🦀

## Wrapping

This paragraph is deliberately long so that you can check how text wraps when
the window is resized. It goes on for a while without saying much: Markdown is
a lightweight markup language for creating formatted text using a plain-text
editor, and the point of a viewer like this one is to show that text quickly
and cleanly, with sensible line lengths, comfortable spacing, and no horizontal
scrolling, whatever the window width happens to be. Averyveryverylongwordwithoutanyspacesatalltoseewhetheritbreaksorspillsoutofthecolumn.
