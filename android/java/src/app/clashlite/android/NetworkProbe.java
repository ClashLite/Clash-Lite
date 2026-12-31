package app.clashlite.android;

import java.io.InputStream;
import java.net.HttpURLConnection;
import java.net.InetSocketAddress;
import java.net.Proxy;
import java.net.URL;
import java.net.SocketTimeoutException;
import java.util.concurrent.ExecutorService;
import java.util.concurrent.Future;
import java.util.concurrent.TimeUnit;
import java.util.concurrent.TimeoutException;

/** The JNI owner polls one handle until completion, cancellation or deadline. */
public final class NetworkProbe {
    private final Future<String> result;
    private final long deadline;
    private volatile HttpURLConnection active;
    private volatile boolean cancelled;

    NetworkProbe(ExecutorService workers, String raw, int port, boolean follow, int bytes) {
        int seconds = bytes == 0 ? 8 : 20;
        deadline = System.nanoTime() + TimeUnit.SECONDS.toNanos(seconds);
        result = workers.submit(() -> measure(new URL(raw), port, follow, bytes, seconds));
    }

    public String poll(boolean cancel) {
        if (!cancel && System.nanoTime() < deadline) {
            try {
                return result.get(80, TimeUnit.MILLISECONDS);
            } catch (TimeoutException pending) {
                return null;
            } catch (InterruptedException e) {
                Thread.currentThread().interrupt();
            } catch (java.util.concurrent.ExecutionException e) {
                return e.getCause() instanceof SocketTimeoutException ? "timeout" : "failed";
            }
        }
        cancelled = true;
        result.cancel(true);
        HttpURLConnection connection = active;
        if (connection != null) connection.disconnect();
        return cancel ? "cancelled" : "timeout";
    }

    private String measure(URL url, int port, boolean follow, int bytes, int seconds) throws Exception {
        if (port < 0 || port > 65535 || bytes < 0 || (bytes > 0 && port == 0)) return "failed";
        Proxy proxy = port == 0 ? Proxy.NO_PROXY :
                new Proxy(Proxy.Type.HTTP, new InetSocketAddress("127.0.0.1", port));
        long start = System.nanoTime();
        for (int hops = 0; hops <= 3; hops++) {
            if (cancelled || url.getUserInfo() != null ||
                    !(url.getProtocol().equals("https") || (hops == 0 && url.getProtocol().equals("http")
                            && url.getHost().equals("127.0.0.1")))) return "failed";
            HttpURLConnection c = (HttpURLConnection) url.openConnection(proxy);
            active = c;
            try {
                if (cancelled) return "cancelled";
                c.setInstanceFollowRedirects(false);
                c.setUseCaches(false);
                c.setRequestMethod(bytes == 0 ? "HEAD" : "GET");
                c.setConnectTimeout(5000);
                c.setReadTimeout(seconds * 1000);
                c.setRequestProperty("Accept-Encoding", "identity");
                int status = c.getResponseCode();
                if (follow && (status == 301 || status == 302 || status == 303 || status == 307 || status == 308)) {
                    url = new URL(url, c.getHeaderField("Location"));
                    continue;
                }
                if (bytes > 0) {
                    if (status != 200 || !"application/octet-stream".equalsIgnoreCase(c.getContentType())) return "failed";
                    try (InputStream stream = c.getInputStream()) {
                        byte[] buf = new byte[32768];
                        int n, total = 0;
                        while ((n = stream.read(buf)) != -1) {
                            if (cancelled || n > bytes - total) return "failed";
                            total += n;
                        }
                        if (total != bytes) return "failed";
                    }
                }
                double elapsed = Math.max(1L, System.nanoTime() - start) / 1e9;
                if (bytes > 0) return status + " " + bytes + " application/octet-stream " + elapsed;
                return status + " " + elapsed + "\n" + url;
            } finally {
                active = null;
                c.disconnect();
            }
        }
        return "failed";
    }
}
