# Getting started

AgentCarousel asks your program a question and checks its answer. Let’s try it with Pizza Bot, a small Python program that figures out how many pizzas to order.

One pizza has **8 slices**. For nine slices, you need two pizzas. We’ll test both, then change one line to see what goes wrong.

Already got **2 / 2 passed** in the README? [Skip to the experiment](#break-the-bot).

## Install AgentCarousel

On macOS or Linux, open Terminal. You’ll need Git and Python 3. The example runs on your computer without an AI model or account.

Copy these three lines, paste them into Terminal and press Enter.

```sh
curl -fsSL https://github.com/agentcarousel/agentcarousel/releases/latest/download/install.sh | sh
export PATH="$HOME/.local/bin:$PATH"
agc --version
```

If you see a version number like `agc 0.15.1`, you’re ready.

## Run your first test

In the same terminal, download the examples and open Pizza Bot’s folder.

```sh
git clone --depth 1 https://github.com/agentcarousel/agentcarousel.git
cd agentcarousel/examples/pizza
```

Run this line.

```sh
agc eval . --execution-mode live --agent-cmd "python3 bot.py"
```

Look for these lines in the results.

```text
✅  PASS  eight-slices
✅  PASS  nine-slices
Results   2 / 2 passed
```

The folder has two files. [bot.py](../examples/pizza/bot.py) calculates the answer. [cases.yaml](../examples/pizza/cases.yaml) lists the questions and the exact answers we expect.

## Break the bot

Open `examples/pizza/bot.py` from the downloaded project in a text editor. Find this line near the top.

```python
    pizzas = math.ceil(slices / 8)
```

Change `ceil` to `floor` and save. Keep the spaces at the start of the line.

```python
    pizzas = math.floor(slices / 8)
```

Run the same test again. You can press the up arrow in Terminal and then Enter.

```sh
agc eval . --execution-mode live --agent-cmd "python3 bot.py"
```

**Only the nine-slice test fails.** Eight divided by eight is exactly one. Nine divided by eight is 1.125. The new code rounds down to one pizza, leaving someone without a slice.

Change `floor` back to `ceil`, save and run the test again. Both tests should pass. You just caught and fixed a regression, a change that broke something that used to work.

## Try your own question

Open `cases.yaml`. In the second test, change `nine-slices` to `seventeen-slices`, `9 slices` to `17 slices` and `Order 2 pizzas.` to `Order 3 pizzas.` Save and run the same command. Both tests should pass again.

## Ready to go further?

<details>
<summary>How the command works and how to connect your own agent</summary>

### Understand the adapter

An adapter connects your program to AgentCarousel. Pizza Bot’s adapter is at the bottom of `bot.py`.

| Part | Meaning |
|---|---|
| `agc eval .` | Run the tests in this folder. The dot means “here.” |
| `--execution-mode live` | Run the program each time. By default, agc replays saved answers. |
| `--agent-cmd "python3 bot.py"` | Start Pizza Bot with Python. |

To try your own agent, replace the math inside `reply(question)` with a call to your app and return its answer. Update the questions and answers in `cases.yaml` to match your task.

[Connect a Python program or a web service](agent-adapter.md) · [Write more tests](fixture-format.md)

</details>

## Need help?

- **Command not found** — Check `git --version`, `python3 --version` and `agc --version`. If only agc is missing, repeat the `export PATH` line in your current terminal.
- **Folder already exists** — Skip the clone command if you already downloaded the project. Open `examples/pizza` inside it.
- **Can’t find bot.py** — Run `ls`. You should see both `bot.py` and `cases.yaml`.

### Install another way

- **Windows** — Download the Windows ZIP from [Releases](https://github.com/agentcarousel/agentcarousel/releases/latest). Extract it and add the folder containing `agc.exe` to PATH. Open a new PowerShell window and run `agc --version`. Use `py bot.py` in place of `python3 bot.py` if you use the Python launcher.
- **Homebrew** — Run `brew install agentcarousel/agentcarousel/agentcarousel`.
- **Rust** — With Rust 1.95 or newer, run `cargo install --locked agentcarousel`.

<details>
<summary>Check your test file or share your results</summary>

### Inspect and validate

Run `agc validate cases.yaml --schema ../../schemas/skill-definition.schema.json` to check the test file for mistakes. To see the details of a run, copy the `agc report show` command printed at the end of the results.

### Export and verify evidence

To share the latest result, run `agc export --last 1 --out result.tar.gz`. Check the files with `agc verify result.tar.gz`. The archive is unsigned, so verification checks file integrity without proving who created it. [Learn about sharing several runs](carousel.md).

</details>
