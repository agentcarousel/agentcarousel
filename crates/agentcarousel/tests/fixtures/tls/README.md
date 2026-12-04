Self-signed test certificate for `localhost` (P-256), used only by the TLS policy tests in
`src/core/tls.rs`. The private key is a throwaway test key, not a secret.

Regenerate with:

```sh
openssl req -x509 -newkey ec -pkeyopt ec_paramgen_curve:prime256v1 -nodes -keyout key.pem \
  -out cert.pem -days 36500 -subj "/CN=localhost" -addext "subjectAltName=DNS:localhost"
openssl x509 -in cert.pem -outform DER -out localhost.crt.der
openssl pkcs8 -topk8 -nocrypt -in key.pem -outform DER -out localhost.key.der
```
