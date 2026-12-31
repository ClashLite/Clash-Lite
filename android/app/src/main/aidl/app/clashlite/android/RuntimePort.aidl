package app.clashlite.android;

// Private to this application. Large documents are staged by the system picker.
interface RuntimePort {
    String exchange(String request, boolean chinese);
    String scanQr(in byte[] luma, int side);
}
