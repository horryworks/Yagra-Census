# Test certificate

`fake-yagra.pem` and `fake-yagra.key` are a self-signed certificate and its key, made only for the
intake tests (a fake Yagra served over TLS on loopback). They name `yagra.example.com`, secure
nothing, and must never be used outside the tests.
