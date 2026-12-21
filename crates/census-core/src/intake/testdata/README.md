# Test certificate

`fake-yagra.pem` and `fake-yagra.key` are a self-signed certificate and its key, made only for the
intake tests (a fake Yagra served over TLS on loopback). They name `yagra.example.com`, secure
nothing, and must never be used outside the tests.

# Test key

`fake-gcp.key` is an RSA key made only for the GCP intake test: the fake Google service account
signs its sign-in assertion with it. It belongs to no Google account and must never be used
outside the tests.
