# What can the agent run?

The greeting test expects one `run_ping` call. That expectation gives the agent no permission to run code.

Before you approve execution, read `.agc/runtime/permissions.json`. Check the exact file, arguments, image and limits. Read any code the application imports, too.

## Check the local environment

- **Built-in skill.** You can run `instructions` and `simulated` without Docker. The `real` mode needs Docker.
- **ADK or Local HTTP.** AGC runs the application in Docker in all three modes.
- **Your own HTTP service.** A service you start yourself runs outside these controls. It can use the network. Keep it away from live transactions.

Use a local Docker engine with a Unix socket on macOS or Linux. Native Windows supports the existing CLI but cannot run these controlled tests.

The greeting and HTTP examples use this Linux AMD64 image.

```sh
docker version
docker image inspect python@sha256:593bd06efe90efa80dc4eee3948be7c0fde4134606dd40d8dd8dbcade98e669c
```

AGC never downloads an image. For another platform, choose a compatible Python image with `agc init --image REPOSITORY@sha256:DIGEST`. A digest identifies the image. Check its source and contents before you trust it.

## What Docker limits

AGC copies only approved files into a temporary workspace. Keep credentials out of the files and image. Each real tool call gets a fresh container.

- The container has a read-only root filesystem. The process has no root privileges, outbound network access, host mounts or Docker socket.
- AGC limits CPU, memory, storage, processes, output and time. It rejects images that declare volumes.
- AGC compares files before and after the call. Only `create` and `modify` rules allow changes. A temporary change can escape this comparison.
- AGC copies no changes back. It removes containers after success, failure, timeout or normal cancellation.

After a crash or forced shutdown, check Docker for leftover containers. Isolation depends on the host kernel and Docker engine. Even an isolated script can print a false result.

## Keep decisions local

Check the destination before you send prompts, code or tool output. Use synthetic data.

AGC stores approvals and baseline receipts under `~/.agc-trust` for each project directory. Review a new checkout separately. Keep that account, `.agc/runtime/`, reports, exported records and CI logs private.
