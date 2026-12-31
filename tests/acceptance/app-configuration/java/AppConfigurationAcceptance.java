// Runs the locked App Configuration scenarios that need the released Java client
// azure-data-appconfiguration 1.12.2, against Azure Double, offline. The .NET client removes "." and
// ".." from a URL's path before it sends the request, as the Python, Go, and JavaScript clients do.
// The Java client sends both as they are.
import com.azure.core.exception.HttpResponseException;
import com.azure.core.http.HttpPipelineCallContext;
import com.azure.core.http.HttpPipelineNextPolicy;
import com.azure.core.http.HttpPipelinePosition;
import com.azure.core.http.HttpResponse;
import com.azure.core.http.policy.HttpPipelinePolicy;
import com.azure.core.util.BinaryData;
import com.azure.core.util.CoreUtils;
import com.azure.core.util.UrlBuilder;
import com.azure.data.appconfiguration.ConfigurationClient;
import com.azure.data.appconfiguration.ConfigurationClientBuilder;
import com.azure.data.appconfiguration.models.SettingSelector;
import java.net.URI;
import java.net.http.HttpClient;
import java.net.http.HttpRequest;
import java.net.http.HttpResponse.BodyHandlers;
import java.nio.file.Files;
import java.nio.file.Path;
import java.util.List;
import java.util.Map;
import reactor.core.publisher.Mono;

public final class AppConfigurationAcceptance {
    private static final String ID = "appconfig-dot-keys";
    private static final String TEST =
        "tests/acceptance/app-configuration/java/AppConfigurationAcceptance.java::testDotKeys";

    public static void main(String[] args) throws Exception {
        if (args.length > 0 && args[0].equals("--versions")) {
            for (int index = 1; index < args.length; index++) {
                System.out.println(CoreUtils.getProperties(args[index] + ".properties").get("version"));
            }
            return;
        }
        if (args.length != 2 || !args[0].equals("--results")) {
            throw new IllegalArgumentException("Pass --results <path> or --versions <package>.");
        }
        String outcome = "passed";
        String detail = "The released client matched the expected result.";
        try {
            testDotKeys();
        } catch (HttpResponseException error) {
            outcome = "failed";
            detail = "Unexpected status " + error.getResponse().getStatusCode() + ".";
        } catch (Exception error) {
            outcome = "failed";
            detail = error.getClass().getSimpleName() + ": " + error.getMessage();
        }
        var result = Map.of("id", ID, "outcome", outcome, "detail", detail, "tests", List.of(TEST));
        Files.writeString(Path.of(args[1]), BinaryData.fromObject(Map.of("cases", List.of(result))).toString());
        // The client's event loop threads would keep the process running.
        System.exit(0);
    }

    private static void testDotKeys() throws Exception {
        ConfigurationClient client = new ConfigurationClientBuilder()
            .connectionString(createStore())
            .addPolicy(new ServedVersion())
            .buildClient();
        client.setConfigurationSetting("a.b", null, "v1");
        for (String key : List.of(".", "..")) {
            try {
                client.setConfigurationSetting(key, null, "v1");
            } catch (HttpResponseException error) {
                int status = error.getResponse().getStatusCode();
                check(status == 400, "The write to " + key + " fails with 400, not " + status + ".");
                check(error.getValue() instanceof Map<?, ?> problem && "key".equals(problem.get("name")),
                    "The 400 names the key: " + error.getValue() + ".");
                continue;
            }
            throw new ScenarioFailure("The write to " + key + " succeeded, and the store holds " + keys(client) + ".");
        }
        check(keys(client).equals(List.of("a.b")), "The refused writes store nothing, but the store holds " + keys(client) + ".");
    }

    private static List<String> keys(ConfigurationClient client) {
        return client.listConfigurationSettings(new SettingSelector()).stream().map(setting -> setting.getKey()).toList();
    }

    // Creates the scenario's own store through the management API, and returns its connection string.
    private static String createStore() throws Exception {
        String portal = System.getenv().getOrDefault("APP_CONFIGURATION_PORTAL", "http://127.0.0.1:7400/");
        var request = HttpRequest.newBuilder(URI.create(portal + "api/management/app-configuration/stores"))
            .header("Content-Type", "application/json")
            .POST(HttpRequest.BodyPublishers.ofString("{\"name\":\"contoso-dot-keys\"}"))
            .build();
        var response = HttpClient.newHttpClient().send(request, BodyHandlers.ofString());
        check(response.statusCode() / 100 == 2, "The management API creates the store: " + response.statusCode() + ".");
        Map<?, ?> store = BinaryData.fromString(response.body()).toObject(Map.class);
        return (String) store.get("connectionString");
    }

    private static void check(boolean condition, String message) {
        if (!condition) {
            throw new ScenarioFailure(message);
        }
    }

    // Asks for the version that the store serves, which this release of the client can't name. The
    // policy runs before the client signs the request, and leaves the path as the client wrote it.
    private static final class ServedVersion implements HttpPipelinePolicy {
        @Override
        public HttpPipelinePosition getPipelinePosition() {
            return HttpPipelinePosition.PER_CALL;
        }

        @Override
        public Mono<HttpResponse> process(HttpPipelineCallContext context, HttpPipelineNextPolicy next) {
            var url = UrlBuilder.parse(context.getHttpRequest().getUrl());
            url.setQueryParameter("api-version", "2026-04-01");
            context.getHttpRequest().setUrl(url.toString());
            return next.process();
        }
    }

    private static final class ScenarioFailure extends RuntimeException {
        ScenarioFailure(String message) {
            super(message);
        }
    }
}
