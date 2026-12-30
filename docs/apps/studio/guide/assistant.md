# Assistant and review

<!-- Written by `cargo xtask studio-docs` from `crates/apps/studio/assets/guide/assistant.md`. Do not edit it here. -->

[ick](../README.md) · [Every feature](../README.md#every-feature)

Ask your own Claude or Codex to do a piece of work in ick, then look at what it made and decide. It works on what you have open, and you can undo what it changes. Nothing it sends for review counts until you accept it.

**To open it:** **View > Assistant**; **View > Review**; **Tools > Settings**; `Cmd+K`, then say what you want.

## What is where

- **Conversations**: The ones about this map or package, and under them the other levels. **Find in what was said** looks through all of them. A gold dot wants something of you, a blue one you have not read
- **New conversation**: Begins another beside this one
- **Connections**: Who answers: Claude, Codex, either through Rush, or Ollama
- **The labels over the box**: What goes along with your words. Press one to leave it out
- **The line under the box**: How much of your plan is used, and what this chat came to. Press it for every limit
- **History > Waiting for you**: Work ready for your verdict, with each proposal's details

## Things people do first

1. **Connect**: Press **Connections**. Claude or Codex has to be on this computer. **Sign in** opens its own sign-in in a terminal, and ick sees no password. Ollama needs no account: open it, and **Download** gets it a model if it has none.
2. **Ask**: Type what you want and press `Return`. Or press `Cmd+K` anywhere, type a question and choose **Ask the assistant** at the end of the list. With no matches, `Return` asks it straight away.
3. **Show it something**: Drop a tag, a thing in the level, a picture or a file on it.
4. **Look at a change**: Each one is a card with what it was and what it is now. **Keep** keeps it, **Take back** puts it back. **Take back** under an answer does that for all it changed.
5. **Look at bigger work**: Open **View > Review** and pick a proposal in History. **Accept** or **Keep** keeps it. **Discard** leaves it out.
6. **Keep it off your level**: Turn on **Work in a copy** in **Tools > Settings**. Its edits then come to History as one set, and a field you have changed since is yours unless you press **Take the change**.
7. **Say it again**: Press **Ask again** under an answer. To change your words first, press your message, then **Edit and send again**.
8. **Answer its question**: Press an answer, or its number, then **Answer**. **You choose** leaves it to the assistant, or say it in your own words in the box.

## When no answer comes

- **The connection went**: It tries again by itself, five times. **Try now** does it at once and **Stop trying** ends it. Your message is kept.
- **Your plan is used up**: **Go on with** another one that is connected, or have your message sent when the plan is back. Leave ick open for that.
- **Signed out**: **Sign in**, and your message goes by itself. **Use another** has another one answer.
- **You stopped it**: **Go on** has it finish. The button beside it takes back what it had changed.

## Skills and tools of your own

1. **Open the settings**: **Tools > Settings**, or **Skills and tools** under **Connections**.
2. **Add a skill**: A skill is a page it reads before a kind of work. **Add from a folder** or **Add from a link** shows what is in it and what it can run. **Add** keeps a copy.
3. **Add tools**: **Add a server** takes the command or the link of an MCP server. The command runs on your computer, so add only what you trust. Keys go in the Keychain.
4. **Test it**: The button beside a server says which tools it brings.
5. **Choose where it is on**: Everywhere, with this package, or off.

It asks you before it uses a tool you added. Nothing in a package from somebody else is added by itself.

## What only you can do

- Accept or keep what was made, turn a package on, and send one out.
- Start what may cost money, save over a file, and delete. When it wants one of these, it shows you a button.

## What Cmd+S keeps

What the assistant changes in a level or a tag waits to be saved like a change of your own, and `Cmd+Z` takes it back. Conversations and the proposals in History are kept by themselves, on this computer.

## What ick can't do yet

- Changes made by Ollama. It answers, and says what to press.
- The assistant in the web browser. It is in ick for your computer.
- Tools from a site that has its own sign-in page. One that takes a key works.

## Its keys

`Cmd` is `Ctrl` on Windows, Linux and in most browsers. [Every key](keys.md) has those that work everywhere.

| Keys | What they do |
|---|---|
| `Tab` | Reach attachments, scope, changes, pictures, connections and settings. Return opens the focused control |
| `Enter` | Send what is written |
| `Shift+Enter` | A new line in the box |
| `Cmd+.` | Stop the answer |

## Read next

- [Guilty Spark](spark.md): somebody who shows you where
- [History](history.md): what waits for your yes
- [Packages](packages.md): what a change belongs to
- [Picture](picture.md): pictures made from words
- [When something is wrong](wrong.md): undo what you do not want
