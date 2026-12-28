package app.clashlite.android;

import java.io.*;
import java.net.*;
import java.nio.charset.StandardCharsets;
import java.nio.file.Files;
import java.util.concurrent.FutureTask;

/** Standalone ADB test. Requests never leave the device. */
public final class HttpSmoke {
    private static final int LIMIT = 20 * 1024 * 1024;

    static void check(boolean condition, String msg) {
        if (!condition) throw new AssertionError(msg);
    }

    static void probe(File dir, String path, int size, int expected) throws Exception {
        File body = File.createTempFile("body", ".tmp", dir);
        File headers = File.createTempFile("hdr", ".tmp", dir);
        try (ServerSocket server = new ServerSocket(0, 1, InetAddress.getByName("127.0.0.1"))) {
            server.setSoTimeout(8000);
            boolean proxy = path.equals("/proxy");
            FutureTask<Void> fixture = new FutureTask<>(() -> {
                for (int i = 0; i < (path.equals("/redirect") ? 2 : 1); i++) {
                    try (Socket connection = server.accept()) {
                        connection.setSoTimeout(8000);
                        BufferedReader in = new BufferedReader(new InputStreamReader(connection.getInputStream()));
                        String request = in.readLine();
                        if (proxy) check(request.startsWith("GET http://example.invalid/"), request);
                        boolean agent = false;
                        for (String h; (h = in.readLine()) != null && !h.isEmpty();)
                            agent |= h.equalsIgnoreCase("User-Agent: ClashLite-test");
                        check(agent, "missing user agent");
                        if (path.equals("/timeout")) { Thread.sleep(5500); return null; }
                        OutputStream out = connection.getOutputStream();
                        if (path.equals("/redirect") && i == 0) {
                            out.write("HTTP/1.1 302 Found\r\nLocation: /final\r\nConnection: close\r\nContent-Length: 0\r\n\r\n".getBytes());
                            continue;
                        }
                        String result = expected == 429 ? "429 Busy" : "200 OK";
                        out.write(("HTTP/1.1 " + result + "\r\nSubscription-Userinfo: upload=7\r\nConnection: close\r\nContent-Length: " + size + "\r\n\r\n").getBytes());
                        if (path.equals("/drip")) {
                            for (int sent = 0; sent < size; sent++) {
                                Thread.sleep(1100);
                                try { out.write(65); out.flush(); } catch (IOException closed) { break; }
                            }
                            continue;
                        }
                        byte[] block = new byte[8192];
                        for (int rest = size; rest > 0; rest -= block.length)
                            out.write(block, 0, Math.min(rest,block.length));
                    }
                }
                return null;
            });
            Thread worker = new Thread(fixture);
            worker.setDaemon(true);
            worker.start();
            String url = proxy ? "http://example.invalid/proxy" : "http://127.0.0.1:" + server.getLocalPort() + path;
            long start = System.nanoTime();
            int status = AndroidBridge.httpGet(url, proxy ? server.getLocalPort() : 0, !proxy,
                    "ClashLite-test", 5, LIMIT, body.getPath(), headers.getPath());
            if (path.equals("/drip")) check(System.nanoTime()-start < 6000000000L, "total timeout");
            fixture.get();
            check(status == expected, path + " status " + status);
            if (status == 200) {
                check(body.length() == size, "truncated body");
                check(new String(Files.readAllBytes(headers.toPath()), StandardCharsets.UTF_8).contains("upload=7"), "headers");
            }
            System.out.println("PASS " + path + " " + size + " " + status);
        } finally {
            body.delete();
            headers.delete();
        }
    }

    public static void main(String[] args) throws Exception {
        java.util.List<String> calls = new java.util.ArrayList<>();
        ClashLiteVpnService.AppRule allow = pkg -> {
            if ("gone".equals(pkg)) throw new android.content.pm.PackageManager.NameNotFoundException();
            calls.add("+" + pkg);
        };
        ClashLiteVpnService.AppRule deny = pkg -> calls.add("-" + pkg);
        String[] apps = {"self", null, "", "a", "a", "b"};
        check(!ClashLiteVpnService.configureApps("self", true, true, null, allow, deny), "empty");
        check(!ClashLiteVpnService.configureApps("self", true, true,
                new String[]{"gone", "self"}, allow, deny), "removed");
        check(ClashLiteVpnService.configureApps("self", true, true, apps, allow, deny), "include");
        check(ClashLiteVpnService.configureApps("self", true, false, apps, allow, deny), "exclude");
        check(ClashLiteVpnService.configureApps("self", false, true, apps, allow, deny), "off");
        check(calls.toString().equals("[+a, +b, -self, -a, -b, -self]"), calls.toString());
        System.out.println("PASS VPN package selection " + calls);
        File dir = new File(args[0]);
        probe(dir,"/redirect",13,200);
        probe(dir,"/proxy",17,200);
        probe(dir,"/busy",0,429);
        for (int n = LIMIT-1; n <= LIMIT+1; n++) probe(dir,"/size",n,n > LIMIT ? -3 : 200);
        probe(dir,"/timeout",0,-5);
        probe(dir,"/drip",6,-5);
        int max = 32 * 1024 * 1024;
        for (int size = max - 1; size <= max + 1; size++) {
            final int count = size;
            File file = File.createTempFile("stage", ".tmp", dir);
            try (InputStream source = new InputStream() {
                int left = count;
                public int read() { return left-- > 0 ? 0 : -1; }
                public int read(byte[] b, int off, int len) {
                    if (left == 0) return -1;
                    int n = Math.min(left, len);
                    left -= n;
                    return n;
                }
            }) {
                File result = FilePickerActivity.stage(source, file);
                check(size > max ? result == null && !file.exists()
                    : file.equals(result) && file.length() == size, "stage " + size);
                System.out.println("PASS stage " + size);
            } finally {
                file.delete();
            }
        }
    }
}
