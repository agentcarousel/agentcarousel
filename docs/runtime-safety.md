# Review execution before you allow it

AGC executes project code only when you grant the specific directory workflow permission to do so. Read every proposed file, including top-level application code, imported code you approve and script arguments. Use a trusted machine and image. An approval lets that code run inside its container. A script can still produce false output.

## Check the local environment

Use Docker on macOS or Linux with a local Unix socket. Native Windows keeps existing CLI workflows. Controlled execution is unavailable there. The built-in simulation needs no Docker engine. An instrumented application runs in Docker even for instruction or simulation tests unless you explicitly supply a separately running loopback HTTP service.

The greeting and HTTP examples use the following Python image. Have the exact approved image installed in the local engine. The example references a Linux AMD64 image. On other architectures, supply a compatible reviewed Python image with `--image REPOSITORY@sha256:DIGEST` during setup.

```sh
docker version
docker image inspect python@sha256:593bd06efe90efa80dc4eee3948be7c0fde4134606dd40d8dd8dbcade98e669c
```

AGC never pulls missing images. Verify the image came from a source you trust. Check its contents, included packages and environment. An image digest identifies bytes and cannot guarantee that the image is safe.

## Check the boundary

* The CLI inspects the local engine and image. It refuses image volumes and starts a disposable, non-root Linux container without a host directory mount, host credentials, the Docker socket or outbound networking.
* The container uses a read-only root, a bounded temporary workspace, dropped capabilities and no new privileges. Its plan limits CPU, memory, storage, processes, output and elapsed time. Only the approved input snapshot is copied. AGC runs the mapped Python entry, with literal reviewed arguments.
* The model runs outside the container. The application communicates with AGC through a bounded pipe. The local service and its client share loopback inside the container. The application and real tool calls use separate disposable environments. Tool calls do not share a working directory.
* File evidence compares the initial and final sandbox files. A write is allowed only for a matching `create` or `modify` rule. Nothing is copied back into the project. This comparison cannot reconstruct a transient write that was undone.
* AGC removes containers when the operation ends, fails, times out or is cancelled normally. After a machine failure, forced kill or daemon outage, inspect Docker for leftover containers before rerunning. Isolation depends on the host kernel and Docker daemon.

## Keep decisions local

A test expectation describes what should happen. A tool rule describes what may happen. A rule cannot prove a request was made, and a generated expectation cannot authorize execution. Decisions and baseline receipts are in a per-directory folder under the user's home directory in `.agc-trust`. Protect that account. A new checkout must be reviewed separately.

The request decision covers prompts, instructions, tool schemas and returned data. Use synthetic data. Inspect the target server and port. An independently running HTTP service is outside Docker protection and may have its own network access. A final response cannot establish hidden tool calls. Do not connect a service that can perform external transactions.

Keep `.agc/runtime/`, exported evidence, HTML reports and CI logs private. The runtime directory gets a local ignore file. Check your version control status, especially if you place exports elsewhere.
