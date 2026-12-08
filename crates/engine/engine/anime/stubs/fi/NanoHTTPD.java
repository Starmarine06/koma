package fi.iki.elonen;

/** Minimal stand-in: Koma doesn't serve local HTTP for extensions, so starting it fails cleanly. */
public abstract class NanoHTTPD {
    public NanoHTTPD(int port) {}
    public void start() throws java.io.IOException { throw new java.io.IOException("local servers aren't available in Koma"); }
    public void stop() {}
    public int getListeningPort() { return 0; }
}
