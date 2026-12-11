package cam.dazz.rust;

import android.app.*;
import android.content.*;
import android.content.pm.*;
import android.database.Cursor;
import android.net.*;
import android.os.*;
import android.provider.Settings;
import android.widget.Toast;
import org.json.*;
import java.io.*;
import java.net.*;
import java.security.MessageDigest;
import java.util.*;

/** Public GitHub releases are the update feed; no account or server is required. */
final class AppUpdates {
    static final String FEED="https://api.github.com/repos/Y-NYM/rust-cam-studio/releases/latest";
    static final String DOWNLOADS="https://github.com/Y-NYM/rust-cam-studio/releases/download/";
    static final long DAY=24*60*60*1000L;
    private final Activity activity;
    private final Handler handler=new Handler(Looper.getMainLooper());
    private final SharedPreferences prefs;
    private final DownloadManager downloads;
    private final ConnectivityManager network;
    private boolean active,checking,verifying,dialogOpen,waitingPermission,readyShown,closed;
    private long retryAfter;
    private Release available;
    private AlertDialog dialog;
    private final Runnable tick=new Runnable(){public void run(){if(!active || closed)return;checkDownload();check();handler.postDelayed(this,60000);}};
    private final ConnectivityManager.NetworkCallback networkCallback=new ConnectivityManager.NetworkCallback(){
        @Override public void onAvailable(Network net){handler.post(()->{retryAfter=0;if(active)check();});}
    };
    private final BroadcastReceiver completed=new BroadcastReceiver(){
        @Override public void onReceive(Context context,Intent intent){if(intent.getLongExtra(DownloadManager.EXTRA_DOWNLOAD_ID,-1)==prefs.getLong("download",-2))checkDownload();}
    };
    AppUpdates(Activity activity){
        this.activity=activity;prefs=activity.getSharedPreferences("updates",0);
        downloads=(DownloadManager)activity.getSystemService(Context.DOWNLOAD_SERVICE);
        network=(ConnectivityManager)activity.getSystemService(Context.CONNECTIVITY_SERVICE);
        IntentFilter filter=new IntentFilter(DownloadManager.ACTION_DOWNLOAD_COMPLETE);
        if(Build.VERSION.SDK_INT>=33)activity.registerReceiver(completed,filter,Context.RECEIVER_EXPORTED);else activity.registerReceiver(completed,filter);
        try{network.registerDefaultNetworkCallback(networkCallback);}catch(RuntimeException ex){android.util.Log.w("RustCamUpdate","Network callback unavailable",ex);}
    }
    void resume(){active=true;handler.removeCallbacks(tick);handler.post(tick);if(waitingPermission){waitingPermission=false;if(activity.getPackageManager().canRequestPackageInstalls())install();}}
    void pause(){active=false;handler.removeCallbacks(tick);}
    void close(){closed=true;pause();if(dialog!=null)dialog.dismiss();activity.unregisterReceiver(completed);try{network.unregisterNetworkCallback(networkCallback);}catch(RuntimeException ignored){}}
    private boolean online(){Network net=network.getActiveNetwork();NetworkCapabilities c=network.getNetworkCapabilities(net);return c!=null && c.hasCapability(NetworkCapabilities.NET_CAPABILITY_INTERNET) && c.hasCapability(NetworkCapabilities.NET_CAPABILITY_VALIDATED);}
    private long installedCode() throws PackageManager.NameNotFoundException {PackageInfo p=activity.getPackageManager().getPackageInfo(activity.getPackageName(),0);return Build.VERSION.SDK_INT>=28?p.getLongVersionCode():p.versionCode;}
    private String installedVersion() throws PackageManager.NameNotFoundException {return activity.getPackageManager().getPackageInfo(activity.getPackageName(),0).versionName;}
    private void check(){
        if(!active || closed || checking || dialogOpen || prefs.contains("download") || prefs.contains("ready") || !online())return;
        long now=System.currentTimeMillis();
        if(available!=null && now<retryAfter){offer();return;}
        if(now<retryAfter)return;available=null;
        retryAfter=now+15*60*1000L;checking=true;
        new Thread(()->{
            Release result=null;
            try{
                HttpURLConnection connection=(HttpURLConnection)new URL(FEED).openConnection();
                connection.setConnectTimeout(15000);connection.setReadTimeout(15000);connection.setRequestProperty("User-Agent","RustCam-Android");connection.setRequestProperty("Accept","application/vnd.github+json");
                try(InputStream in=connection.getInputStream();ByteArrayOutputStream out=new ByteArrayOutputStream()){
                    byte[] buffer=new byte[8192];int n;while((n=in.read(buffer))!=-1){if(out.size()+n>1024*1024)throw new IOException("Release response too large");out.write(buffer,0,n);}
                    result=Release.parse(new JSONObject(out.toString("UTF-8")),installedVersion());
                }finally{connection.disconnect();}
                final Release next=result;handler.post(()->{checking=false;retryAfter=System.currentTimeMillis()+6*60*60*1000L;available=next;offer();});
            }catch(Exception ex){android.util.Log.w("RustCamUpdate","Will retry update check",ex);handler.post(()->checking=false);}
        },"RustCam-update-check").start();
    }
    private void offer(){
        if(!active || closed || dialogOpen || available==null || ((DazzActivity)activity).recording)return;
        if(available.version.equals(prefs.getString("laterVersion","")) && System.currentTimeMillis()<prefs.getLong("later",0))return;
        final Release release=available;dialogOpen=true;
        dialog=new AlertDialog.Builder(activity).setTitle("Rust Cam "+release.version)
            .setMessage("Доступно обновление. Скачать его сейчас? Размер: "+Math.max(1,release.size/1024/1024)+" МБ.")
            .setPositiveButton("Обновить",(d,w)->download(release))
            .setNegativeButton("Позже",(d,w)->later(release.version)).setOnCancelListener(d->later(release.version)).create();
        dialog.setOnDismissListener(d->dialogOpen=false);dialog.show();
    }
    private void later(String version){available=null;prefs.edit().putString("laterVersion",version).putLong("later",System.currentTimeMillis()+DAY).apply();}
    static File file(Context context){return new File(context.getExternalFilesDir(Environment.DIRECTORY_DOWNLOADS),"RustCam-update.apk");}
    private void download(Release release){
        try{
            File file=file(activity);if(file.exists() && !file.delete())throw new IOException("Не удалось заменить предыдущую загрузку");
            DownloadManager.Request request=new DownloadManager.Request(Uri.parse(release.url))
                .setTitle("Rust Cam "+release.version).setDescription("Загрузка обновления")
                .setNotificationVisibility(DownloadManager.Request.VISIBILITY_VISIBLE_NOTIFY_COMPLETED)
                .setMimeType("application/vnd.android.package-archive").setDestinationUri(Uri.fromFile(file));
            long id=downloads.enqueue(request);
            prefs.edit().putLong("download",id).putString("digest",release.digest).putString("version",release.version).putLong("size",release.size).remove("ready").apply();
            readyShown=false;Toast.makeText(activity,"Обновление скачивается автоматически",Toast.LENGTH_LONG).show();
        }catch(Exception ex){failure(ex.getMessage());}
    }
    private void checkDownload(){
        if(closed || verifying)return;
        if(prefs.contains("ready")){
            try{if(Release.compare(prefs.getString("ready","0.0.0"),installedVersion())<=0){prefs.edit().remove("ready").apply();file(activity).delete();return;}}catch(Exception ignored){}
            if(active && !readyShown && !dialogOpen && System.currentTimeMillis()>=prefs.getLong("installLater",0))showReady();return;
        }
        long id=prefs.getLong("download",-1);if(id<0)return;
        try(Cursor cursor=downloads.query(new DownloadManager.Query().setFilterById(id))){
            if(cursor==null || !cursor.moveToFirst()){prefs.edit().remove("download").apply();return;}
            int status=cursor.getInt(cursor.getColumnIndexOrThrow(DownloadManager.COLUMN_STATUS));
            if(status==DownloadManager.STATUS_FAILED){prefs.edit().remove("download").apply();failure("Не удалось скачать обновление. Повторим предложение позже.");return;}
            if(status!=DownloadManager.STATUS_SUCCESSFUL)return;
        }
        verifying=true;
        new Thread(()->{
            try{
                verifyArchive(activity,file(activity),prefs.getString("digest",""),prefs.getLong("size",0),installedCode(),prefs.getString("version",""));
                handler.post(()->{verifying=false;prefs.edit().putString("ready",prefs.getString("version","")).remove("download").remove("installLater").apply();if(active && !closed)showReady();});
            }catch(Exception ex){handler.post(()->{verifying=false;prefs.edit().remove("download").apply();file(activity).delete();failure("Проверка обновления не пройдена: "+ex.getMessage());});}
        },"RustCam-update-verify").start();
    }
    private void showReady(){
        if(closed || dialogOpen || !active)return;readyShown=true;dialogOpen=true;
        dialog=new AlertDialog.Builder(activity).setTitle("Обновление скачано").setMessage("Установить Rust Cam "+prefs.getString("ready","")+"? Фотографии и настройки сохранятся.")
            .setPositiveButton("Установить",(d,w)->install())
            .setNegativeButton("Позже",(d,w)->postponeInstall()).setOnCancelListener(d->postponeInstall()).create();
        dialog.setOnDismissListener(d->dialogOpen=false);dialog.show();
    }
    private void postponeInstall(){prefs.edit().putLong("installLater",System.currentTimeMillis()+DAY).apply();readyShown=false;}
    private void install(){
        if(closed)return;
        if(!activity.getPackageManager().canRequestPackageInstalls()){
            waitingPermission=true;
            Toast.makeText(activity,"Разрешите Rust Cam устанавливать обновления и вернитесь в приложение",Toast.LENGTH_LONG).show();
            try{activity.startActivity(new Intent(Settings.ACTION_MANAGE_UNKNOWN_APP_SOURCES,Uri.parse("package:"+activity.getPackageName())));}catch(RuntimeException ex){waitingPermission=false;failure(ex.getMessage());}
            return;
        }
        try{
            Uri uri=Uri.parse("content://cam.dazz.rust.updates/update.apk");
            Intent intent=new Intent(Intent.ACTION_VIEW).setDataAndType(uri,"application/vnd.android.package-archive").addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION);
            intent.setClipData(ClipData.newRawUri("Rust Cam update",uri));activity.startActivity(intent);
            postponeInstall();
        }catch(RuntimeException ex){failure("Не удалось открыть установщик: "+ex.getMessage());}
    }
    private void failure(String message){
        if(closed)return;retryAfter=System.currentTimeMillis()+15*60*1000L;
        if(available!=null)later(available.version);
        if(active)Toast.makeText(activity,message,Toast.LENGTH_LONG).show();
    }
    static void verifyArchive(Context context,File file,String digest,long size,long installed,String version) throws Exception {
        if(file.length()!=size || size<=0)throw new IOException("размер файла");
        MessageDigest sha=MessageDigest.getInstance("SHA-256");try(InputStream in=new FileInputStream(file)){byte[] b=new byte[65536];int n;while((n=in.read(b))!=-1)sha.update(b,0,n);}
        StringBuilder hex=new StringBuilder();for(byte b:sha.digest())hex.append(String.format(Locale.US,"%02x",b&255));
        if(!hex.toString().equals(digest))throw new IOException("SHA-256");
        PackageManager pm=context.getPackageManager();int flags=Build.VERSION.SDK_INT>=28?PackageManager.GET_SIGNING_CERTIFICATES:PackageManager.GET_SIGNATURES;
        PackageInfo incoming=pm.getPackageArchiveInfo(file.getAbsolutePath(),flags),current=pm.getPackageInfo(context.getPackageName(),flags);
        if(incoming==null || !context.getPackageName().equals(incoming.packageName))throw new IOException("пакет приложения");
        long code=Build.VERSION.SDK_INT>=28?incoming.getLongVersionCode():incoming.versionCode;
        if(code<=installed || !version.equals(incoming.versionName))throw new IOException("версия APK");
        Signature[] a=Build.VERSION.SDK_INT>=28?incoming.signingInfo.getApkContentsSigners():incoming.signatures;
        Signature[] b=Build.VERSION.SDK_INT>=28?current.signingInfo.getApkContentsSigners():current.signatures;
        if(a==null || b==null || a.length==0 || !new HashSet<>(Arrays.asList(a)).equals(new HashSet<>(Arrays.asList(b))))throw new IOException("ключ подписи");
    }
    static final class Release {
        final String version,url,digest;final long size;
        Release(String version,String url,String digest,long size){this.version=version;this.url=url;this.digest=digest;this.size=size;}
        static int compare(String a,String b){
            String[] x=a.replaceFirst("^v","").split("\\."),y=b.replaceFirst("^v","").split("\\.");
            if(x.length!=3 || y.length!=3)throw new IllegalArgumentException("Expected major.minor.patch");
            for(int i=0;i<3;i++){if(!x[i].matches("[0-9]{1,9}") || !y[i].matches("[0-9]{1,9}"))throw new IllegalArgumentException("Invalid version");int c=Long.compare(Long.parseLong(x[i]),Long.parseLong(y[i]));if(c!=0)return c;}return 0;
        }
        static Release parse(JSONObject json,String installed) throws Exception {
            if(json.optBoolean("draft") || json.optBoolean("prerelease"))return null;
            Release best=null;JSONArray assets=json.getJSONArray("assets");
            for(int i=0;i<assets.length();i++){
                JSONObject a=assets.getJSONObject(i);String name=a.getString("name");
                if(!name.matches("Rust-Cam-[0-9]+\\.[0-9]+\\.[0-9]+\\.apk"))continue;
                String version=name.substring(9,name.length()-4),url=a.getString("browser_download_url"),digest=a.optString("digest","");long size=a.optLong("size");
                if(compare(version,installed)<=0 || !url.startsWith(DOWNLOADS) || url.contains("..") || !url.endsWith("/"+name) || !digest.matches("sha256:[a-f0-9]{64}") || size<=0 || size>300*1024*1024L)continue;
                if(best==null || compare(version,best.version)>0)best=new Release(version,url,digest.substring(7),size);
            }return best;
        }
    }
}
