FROM python@sha256:593bd06efe90efa80dc4eee3948be7c0fde4134606dd40d8dd8dbcade98e669c
COPY wheels /opt/wheels
COPY requirements.lock /opt/requirements.lock
RUN python3 -I -m pip --isolated install --disable-pip-version-check --no-cache-dir --no-index --find-links=/opt/wheels --require-hashes --only-binary=:all: -r /opt/requirements.lock && python3 -I -m pip check
ENV HOME=/work TMPDIR=/work
USER 65534:65534
