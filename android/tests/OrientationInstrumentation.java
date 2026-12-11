package cam.dazz.rust.tests;
import android.app.*;
import android.content.*;
import android.media.*;
import android.os.*;
import java.io.*;
import java.lang.reflect.*;
import java.nio.*;
import java.util.concurrent.*;

public final class OrientationInstrumentation extends Instrumentation {
    private Bundle arguments;
    public void onCreate(Bundle args){arguments=args;start();}
    static Object get(Object o,String n) throws Exception {Field f=o.getClass().getDeclaredField(n);f.setAccessible(true);return f.get(o);}
    static void set(Object o,String n,Object v) throws Exception {Field f=o.getClass().getDeclaredField(n);f.setAccessible(true);f.set(o,v);}
    static void require(boolean b,String message){if(!b)throw new AssertionError(message);}
    interface Action{void run() throws Exception;}
    void main(Action a){runOnMainSync(()->{try{a.run();}catch(Exception e){throw new RuntimeException(e);}});}
    Object engine(Activity a,Object old) throws Exception {
        for(int i=0;i<120;i++){Object e=get(a,"engine");if(e!=null && e!=old && get(e,"readback")!=null)return e;SystemClock.sleep(250);}throw new AssertionError("No new camera frame");
    }
    void preview(Activity a,Object e,String name,File out) throws Exception {
        CountDownLatch ready=new CountDownLatch(1);
        ((Handler)get(e,"handler")).post(()->{try{
            ByteBuffer buffer=((ByteBuffer)get(e,"readback")).duplicate();
            buffer.clear();byte[] b=new byte[buffer.remaining()];buffer.get(b);
            float aspect=(Float)get(e,"aspect");int w=aspect>=1?480:360,h=Math.max(32,Math.min(1200,(int)(w/aspect)));
            try(OutputStream f=new FileOutputStream(new File(out,name+".rgba"))){f.write(b);}
            try(java.io.Writer f=new FileWriter(new File(out,name+".json"))){f.write("{\"width\":"+w+",\"height\":"+h+"}");}
        }catch(Exception ex){throw new RuntimeException(ex);}finally{ready.countDown();}});
        require(ready.await(10,TimeUnit.SECONDS),"Preview timeout");
    }
    void photo(Activity a,String name,File out) throws Exception {
        CountDownLatch ready=new CountDownLatch(1);Handler handler=(Handler)get(a,"cameraHandler");ImageReader reader=(ImageReader)get(a,"jpeg");
        handler.post(()->reader.setOnImageAvailableListener(r->{try(Image image=r.acquireLatestImage()){
            if(image!=null){ByteBuffer b=image.getPlanes()[0].getBuffer();byte[] bytes=new byte[b.remaining()];b.get(bytes);try(OutputStream f=new FileOutputStream(new File(out,name+".jpg"))){f.write(bytes);}set(a,"capturePending",false);}
        }catch(Exception ex){throw new RuntimeException(ex);}finally{ready.countDown();}},handler));
        require((Boolean)a.getClass().getMethod("takePhoto").invoke(a),"Photo rejected");require(ready.await(12,TimeUnit.SECONDS),"Photo timeout");
    }
    public void onStart(){Bundle result=new Bundle();try{
        Activity a=startActivitySync(new Intent().setClassName("cam.dazz.rust","cam.dazz.rust.DazzActivity").addFlags(Intent.FLAG_ACTIVITY_NEW_TASK));
        File out=new File(a.getFilesDir(),"orientation-check");out.mkdirs();
        Object e=engine(a,null);
        for(String facing:new String[]{"back","front"}){
            if(facing.equals("front")){
                Object old=e;require((Boolean)a.getClass().getMethod("flipCamera").invoke(a),"No front camera");e=engine(a,old);
            }
            // The preview must be from the new engine, not the last frame of the previous camera.
            SystemClock.sleep(700);preview(a,e,facing,out);photo(a,facing,out);
            for(float ratio:new float[]{0.85f,16f/9f,1f}){
                float[] film=((float[])get(a,"film")).clone();
                main(()->a.getClass().getMethod("setFilm",float[].class,byte[][].class,float.class).invoke(a,film,new byte[5][],ratio));
                SystemClock.sleep(1000);
                if(ratio!=1f)preview(a,e,facing+(ratio<1?"-portrait":"-video"),out);
            }
        }
        result.putString("result","PASS: actual GPU preview and sensor-oriented JPEG captured for both cameras");finish(Activity.RESULT_OK,result);
    }catch(Throwable ex){result.putString("failure",android.util.Log.getStackTraceString(ex));finish(Activity.RESULT_CANCELED,result);}}
}
