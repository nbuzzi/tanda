# 062: Files of a form

A form that sends files uses `multipart/form-data`. A route takes such files as values of a record of the builtins, `Upload { name: Str, type: Str, data: Bytes }`.

## The shape

- The name is not `File`, which is what `files` and `stat` give already.
- A file arrives as the body does when a handler takes `Bytes`: by the type of the parameter, checked before the program runs. An `Upload`, `Option<Upload>` or `[Upload]` parameter takes the field of its name, and a struct takes such fields beside its texts, also as `Result<T, Form>`. There is no function that takes a body apart by hand: it would leave the limits and the kind of the body to each program.
- `req.body` of such a route is empty, with the checker rule of `Bytes`: a function that would look at it is refused.
- A route with uploads takes `multipart/form-data` only, and a route without them does not take it. So no program gets files that it has not asked for.
- The whole body is in memory, as every body is. Writing files to disk while they arrive would need a place for temporary files, rules to remove them, and a second kind of body. The most that a body may have is 64 MB.

## What the client says

Some clients, such as that of .NET, say the name of a file twice, as `filename` and as `filename*`. The name is that of `filename`, and `filename*` is not read: two names of one file invite one program to check the one and use the other. Alone, `filename*` is refused, and so is one with a sign that RFC 8187 does not write it with, because another reader could see it end elsewhere.

`name` could be joined to a folder by a program that does not think about it. A type of its own that cannot become a path would be stronger, but it would need a new type through the whole language for one field. So the text is made harmless where it comes in: one name of a file, without folders, dots in front, control characters or the names of devices of Windows. It can still be the name of a file that is there already, and the documentation says to make your own.

`type` is only what the client says. Nothing is guessed from the bytes.

## Limits

| | Without `@limit` | Most |
|---|---|---|
| `body` | 1 MB | 64 MB |
| `file` | what the body may have | 64 MB |
| `parts` | 100 | 1000 |
| `part header` | 8 KB | 64 KB |

The size of the whole body is refused from `Content-Length`, or chunk by chunk, before it is kept. The parser then makes one pass without recursion, and looks for the end of the headers of a part no further than their limit.

## The page

Without `enctype="multipart/form-data"` a browser sends the names of files and not the files. The script of a page follows the same rule, so a form means the same with and without it. For a form with that `enctype` it sends the `FormData` as it is; other forms go as JSON, and their files are left out. `on:input` and `on:change` never send a file.

## Other sites

A page of another site can send `multipart/form-data` without asking first. The check of `Sec-Fetch-Site` and `Origin` holds for every request that is not a GET, so nothing new was needed, and guards are asked before the body is taken apart.

## Native code

Programs with routes run in the interpreter, also with `--native` and `--llvm`. There is no second parser.
