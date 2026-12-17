#import <UIKit/UIKit.h>

// Constant 60 Hz load above the touch marker, no external resources.
@interface Fixture : UIResponder <UIApplicationDelegate, UIWindowSceneDelegate>
@property(nonatomic, strong) UIWindow *window;
@property(nonatomic, strong) UIView *bar;
@end

@implementation Fixture
- (void)scene:(UIScene *)scene willConnectToSession:(UISceneSession *)session
      options:(UISceneConnectionOptions *)options {
    self.window = [[UIWindow alloc] initWithWindowScene:(UIWindowScene *)scene];
    UIViewController *controller = [UIViewController new];
    self.window.rootViewController = controller;
    UIView *view = controller.view;
    view.backgroundColor = UIColor.blackColor;
    [view addGestureRecognizer:[[UITapGestureRecognizer alloc] initWithTarget:self action:@selector(tap)]];
    self.bar = [[UIView alloc] initWithFrame:CGRectMake(0, 100, 40, 100)];
    self.bar.backgroundColor = UIColor.greenColor;
    [view addSubview:self.bar];
    [self.window makeKeyAndVisible];
    CADisplayLink *link = [CADisplayLink displayLinkWithTarget:self selector:@selector(step:)];
    link.preferredFrameRateRange = CAFrameRateRangeMake(60, 60, 60);
    [link addToRunLoop:NSRunLoop.mainRunLoop forMode:NSRunLoopCommonModes];
}
- (void)step:(CADisplayLink *)link {
    self.bar.center = CGPointMake(20 + (self.window.bounds.size.width - 40) * fmod(link.timestamp, 1), 150);
}
- (void)tap {
    UIView *view = self.window.rootViewController.view;
    view.backgroundColor = [view.backgroundColor isEqual:UIColor.blackColor] ? UIColor.whiteColor : UIColor.blackColor;
}
@end

int main(int argc, char **argv) {
    @autoreleasepool { return UIApplicationMain(argc, argv, nil, @"Fixture"); }
}
