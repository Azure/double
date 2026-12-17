"""Verify Python discovery evidence with synthetic requests and no connections."""

from contextlib import redirect_stdout
from io import StringIO
import json
import unittest
from unittest.mock import Mock, patch
from urllib.parse import urlencode

from azure.core.exceptions import ClientAuthenticationError
from azure.core.pipeline.transport import HttpRequest, RequestsTransport

import run


class CertificateObservationTests(unittest.TestCase):
    def test_only_observed_https_is_reported_as_https(self):
        tenant = f"/{run.CERTIFICATE_TENANT}"
        origin = "https://localhost"
        discovery = "/common/discovery/instance"

        for prefix in ("https:", "http:", ""):
            with self.subTest(scheme=prefix):
                case = run.Cases()
                case.sign_in = origin
                case.register_certificate_client = Mock()
                output = StringIO()

                def certificate_client(pem, authority):
                    observed = run.Observe("unused")
                    case.addCleanup(observed.close)

                    def set_secret(*_):
                        if authority == origin:
                            query = urlencode({
                                "authorization_endpoint": f"{origin}{tenant}/oauth2/v2.0/authorize",
                                "api-version": "1.0",
                            })
                            request = HttpRequest("GET", f"{prefix}//login.microsoftonline.com{discovery}?{query}")
                            with patch.object(RequestsTransport, "send", side_effect=ClientAuthenticationError("synthetic")):
                                observed.send(request)
                        else:
                            request = HttpRequest("GET", f"{origin}/dstsv2{tenant}/.well-known/openid-configuration")
                            response = Mock(status_code=501, headers={}, **{"body.return_value": b""})
                            with patch.object(RequestsTransport, "send", return_value=response):
                                observed.send(request)
                            raise ClientAuthenticationError("synthetic")

                    return Mock(set_secret=set_secret), observed, Mock(calls=[])

                case.certificate_client = certificate_client
                with patch("run.throwaway_certificate", return_value=(b"", b"")), redirect_stdout(output):
                    if prefix == "https:":
                        case.test_python_certificate_needs_instance_discovery()
                    else:
                        with self.assertRaises(AssertionError):
                            case.test_python_certificate_needs_instance_discovery()
                records = [json.loads(line.removeprefix("request-evidence: "))
                           for line in output.getvalue().splitlines()]
                if prefix == "https:":
                    self.assertEqual(records[0], {"destination": "https://login.microsoftonline.com",
                                                 "method": "GET", "path": discovery, "status": None,
                                                 "authenticated": False})
                else:
                    self.assertEqual(records, [])
                case.doCleanups()


if __name__ == "__main__":
    unittest.main()
