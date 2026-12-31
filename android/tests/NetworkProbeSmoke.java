package app.clashlite.android;

import com.sun.net.httpserver.HttpServer;
import java.net.InetSocketAddress;
import java.util.concurrent.Executors;
import java.util.concurrent.TimeUnit;

/** Desktop JDK smoke test of the same transport used by Android's JNI probes. */
public final class NetworkProbeSmoke {
    private static String finish(NetworkProbe probe) {
        String value;
        while ((value = probe.poll(false)) == null) { /* bounded wait */ }
        return value;
    }

    public static void main(String[] args) throws Exception {
        var server = HttpServer.create(new InetSocketAddress("127.0.0.1", 0), 0);
        var workers = Executors.newFixedThreadPool(2);
        var handlers = Executors.newCachedThreadPool();
        server.setExecutor(handlers);
        server.createContext("/", request -> {
            try {
                if (request.getRequestURI().getPath().equals("/slow")) {
                    try { Thread.sleep(30000); }
                    catch (InterruptedException e) { Thread.currentThread().interrupt(); }
                }
                if (request.getRequestMethod().equals("HEAD")) {
                    request.sendResponseHeaders(204, -1);
                } else {
                    request.getResponseHeaders().add("Content-Type", "application/octet-stream");
                    request.sendResponseHeaders(200, 1024);
                    request.getResponseBody().write(new byte[1024]);
                }
            } finally { request.close(); }
        });
        server.start();
        int port = server.getAddress().getPort();
        String home = "http://127.0.0.1:" + port + "/";
        String target = "http://127.0.0.1:1/";
        try {
            assert finish(new NetworkProbe(workers, home, 0, false, 0)).startsWith("204 ");
            assert finish(new NetworkProbe(workers, target, port, false, 0)).startsWith("204 ");
            assert finish(new NetworkProbe(workers, target, port, false, 1024)).startsWith("200 1024 ");
            for (int bytes : new int[]{1023, 1025}) {
                assert finish(new NetworkProbe(workers, target, port, false, bytes)).equals("failed");
            }
            assert finish(new NetworkProbe(workers, home, 0, false, 1024)).equals("failed");
            for (int via : new int[]{0, port}) {
                String url = via == 0 ? home : target;
                NetworkProbe head = new NetworkProbe(workers, url + "slow", via, false, 0);
                assert head.poll(false) == null;
                assert head.poll(true).equals("cancelled");
                assert finish(new NetworkProbe(workers, url, via, false, 0)).startsWith("204 ");
            }
            NetworkProbe cancelled = new NetworkProbe(workers, target + "slow", port, false, 1024);
            assert cancelled.poll(false) == null;
            assert cancelled.poll(true).equals("cancelled");
            NetworkProbe direct = new NetworkProbe(workers, home + "slow", 0, false, 0);
            NetworkProbe proxy = new NetworkProbe(workers, target + "slow", port, false, 0);
            assert finish(direct).equals("timeout");
            assert finish(proxy).equals("timeout");
            assert finish(new NetworkProbe(workers, target + "slow", port, false, 1024)).equals("timeout");
            assert finish(new NetworkProbe(workers, target, port, false, 1024)).startsWith("200 1024 ");
            workers.shutdown();
            assert workers.awaitTermination(3, TimeUnit.SECONDS);
            System.out.println("PASS direct, proxy, size, cancellation and timeout");
        } finally {
            server.stop(0);
            handlers.shutdownNow();
            workers.shutdownNow();
            assert workers.awaitTermination(3, TimeUnit.SECONDS);
        }
    }
}
